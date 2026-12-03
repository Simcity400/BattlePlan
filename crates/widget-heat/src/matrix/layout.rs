use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use scene_marks::{Color, Rect, ShapedText, Stamp, Tween};
use scene_style::{RampKind, TypeRole};
use widget_core::art::unshown;
use widget_core::ctx::readable_on;
use widget_core::model::RowKey;
use widget_core::stamp::{row_stamp, unchanged};
use widget_core::{Art, Ctx, ListState, Look, Previous, Rows, Shown, TextValue};

use crate::legend::{self, Entry, Legend, Sample};
use crate::matrix::facts::{self, CellFacts, Census, Said, Tally};
use crate::matrix::family::HeatMatrix;
use crate::matrix::model::{MCell, MatrixModel, col};

const DASH: &str = "\u{2014}";

fn is_dash(w: &str) -> bool {
    w == DASH
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MatrixTarget {
    Row(RowKey),
    Cell(RowKey, Arc<str>),
    Margin(RowKey),
    Column(Arc<str>),
}

impl MatrixTarget {
    pub fn row(&self) -> Option<&RowKey> {
        match self {
            MatrixTarget::Row(k) | MatrixTarget::Cell(k, _) | MatrixTarget::Margin(k) => Some(k),
            MatrixTarget::Column(_) => None,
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
    pub label: Option<(f32, ShapedText, Color)>,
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
    pub label: Option<(f32, ShapedText, Color)>,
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
    pub col_name_h: f32,
    pub col_head_h: f32,
    pub grid: Rect,
    pub margin: Option<Rect>,
    pub legend: Option<Rect>,
    pub cw: f32,
    pub ch: f32,
    pub gutter: f32,
    pub names: bool,
    pub flags: bool,
    pub wide: bool,
    pub column_names: bool,
    pub use_row_tags: bool,
    pub use_col_tags: bool,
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
    pub legend_marks: legend::Placed,
    pub corner: Option<(f32, ShapedText)>,
    pub margin_head: Option<(f32, ShapedText)>,
    pub columns: Vec<PlacedColumn>,
    pub bands: Vec<Band>,
    pub visible: Vec<PlacedRow>,
    pub chrome: Stamp,
    pub heads: Stamp,
    pub overlay: Stamp,
    pub most: Option<f64>,
    pub sums: Sums,
    pub next_sums: Option<Sums>,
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

    pub fn margin_rect(&self, model: &MatrixModel, row: &RowKey) -> Option<Rect> {
        let head = self.head_rect(model, row)?;
        let m = self.geo.margin?;
        Some(Rect::new(m.x0, head.y0, m.x1, head.y1))
    }

    pub fn column_rect(&self, model: &MatrixModel, column: &str) -> Option<Rect> {
        let c = model.columns.position(&RowKey::from(column))? as f32;
        let g = &self.geo;
        let x = g.grid.x0 - self.scroll_x + c * g.cw;
        Some(Rect::new(x, g.top + g.band_h, x + g.cw, g.grid.y0))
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
        match target {
            MatrixTarget::Column(c) => self.model.columns.position(&RowKey(c.clone())).map(|_| 0),
            MatrixTarget::Row(k) => self.model.rows.position(k),
            MatrixTarget::Cell(k, c) => {
                let i = self.model.rows.position(k)?;
                self.model.columns.position(&RowKey(c.clone())).map(|_| i)
            }
            MatrixTarget::Margin(k) => {
                let i = self.model.rows.position(k)?;
                self.layout.geo.margin.is_some().then_some(i)
            }
        }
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

fn same_cell(a: &MCell, b: &MCell) -> bool {
    match (a, b) {
        (MCell::Base(x), MCell::Base(y)) => x.same_storage(y),
        (MCell::Entries(x), MCell::Entries(y)) => Arc::ptr_eq(x, y),
        (MCell::Entry(x), MCell::Entry(y)) => x == y,
        _ => false,
    }
}

fn same_keys(a: &widget_core::model::Table<widget_core::model::Cell>, b: &widget_core::model::Table<widget_core::model::Cell>) -> bool {
    a.columns() == b.columns() && a.len() == b.len() && a.rows().iter().zip(b.rows()).all(|(x, y)| Arc::ptr_eq(&x.key.0, &y.key.0) || x.key == y.key)
}

fn has_art<C>(t: &widget_core::model::Table<C>, base: impl Fn(&C) -> &widget_core::model::Cell) -> bool {
    let Some(a) = t.column(col::ART) else { return false };
    t.rows().iter().any(|r| r.cells.get(a).is_some_and(|c| base(c).art().is_some()))
}

fn has_groups<C>(t: &widget_core::model::Table<C>, base: impl Fn(&C) -> &widget_core::model::Cell) -> bool {
    let Some(a) = t.column(col::GROUP) else { return false };
    t.rows().iter().any(|r| r.cells.get(a).is_some_and(|c| base(c).key().is_some()))
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sums {
    pub tally: Tally,
    art_rows: usize,
    names: BTreeMap<u32, usize>,
    trailing: BTreeMap<u32, usize>,
    most: BTreeMap<widget_core::Fixed, usize>,
    art_cols: bool,
    group_cols: bool,
}

fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K, add: bool) {
    if add {
        *map.entry(key).or_default() += 1;
    } else if let std::collections::btree_map::Entry::Occupied(mut e) = map.entry(key) {
        *e.get_mut() -= 1;
        if *e.get() == 0 {
            e.remove();
        }
    }
}

impl Sums {
    fn of(model: &MatrixModel, cx: &Ctx<'_>) -> Sums {
        let mut s = Sums {
            tally: Tally::default(),
            art_rows: 0,
            names: BTreeMap::new(),
            trailing: BTreeMap::new(),
            most: BTreeMap::new(),
            art_cols: has_art(&model.columns, |c| c),
            group_cols: has_groups(&model.columns, |c| c),
        };
        for i in 0..model.rows.len() {
            s.row(model, i, true, cx);
        }
        s
    }

    fn row(&mut self, m: &MatrixModel, i: usize, add: bool, cx: &Ctx<'_>) {
        self.tally.row(m, i, add);
        self.head(m, i, add, cx);
    }

    fn head(&mut self, m: &MatrixModel, i: usize, add: bool, cx: &Ctx<'_>) {
        let st = &cx.styles.heat_matrix;
        let base = |name: &str| m.rows.column(name).and_then(|c| m.rows.get(i, c)).map(MCell::base);
        if base(col::ART).is_some_and(|c| c.art().is_some()) {
            self.art_rows = if add { self.art_rows + 1 } else { self.art_rows.saturating_sub(1) };
        }
        let name = cx.text.width(&facts::row_head(m, i).name.drawn, &cx.ty(st.name_font));
        bump(&mut self.names, name.max(0.0).to_bits(), add);
        if let Some(t) = base(col::TRAILING).and_then(|c| c.text()) {
            bump(&mut self.trailing, cx.text.width(&facts::name_of(t).drawn, &cx.ty(st.head_font)).max(0.0).to_bits(), add);
        }
        if let Some(x) = base(col::CAP).and_then(|c| c.value()).or_else(|| base(col::MARGIN).and_then(|c| c.value())).and_then(|v| v.measured()) {
            bump(&mut self.most, x, add);
        }
    }

    fn moved(mut self, pm: &MatrixModel, m: &MatrixModel, cx: &Ctx<'_>) -> Option<(Sums, bool)> {
        if pm.spec != m.spec || pm.rows.len() != m.rows.len() {
            return None;
        }
        let mut same = true;
        let at = |keys: &[&str]| keys.iter().filter_map(|k| m.rows.column(k)).collect::<Vec<usize>>();
        let (cells, heads) = (at(&[col::CELLS, col::ABSENT]), at(&[col::NAME, col::SHORT, col::ART, col::TRAILING, col::MARGIN, col::CAP]));
        let kept = |x: &widget_core::model::Row<MCell>, y: &widget_core::model::Row<MCell>, cols: &[usize]| {
            cols.iter().all(|&c| x.cells.get(c).zip(y.cells.get(c)).is_some_and(|(a, b)| same_cell(a, b) || a == b))
        };
        for (i, (x, y)) in pm.rows.rows().iter().zip(m.rows.rows()).enumerate() {
            if !Arc::ptr_eq(&x.key.0, &y.key.0) && x.key != y.key {
                return None;
            }
            if !kept(x, y, &cells) {
                same = false;
                self.tally.row(pm, i, false);
                self.tally.row(m, i, true);
            }
            if !kept(x, y, &heads) {
                same = false;
                self.head(pm, i, false, cx);
                self.head(m, i, true, cx);
            }
        }
        self.art_cols = has_art(&m.columns, |c| c);
        self.group_cols = has_groups(&m.columns, |c| c);
        Some((self, same))
    }

    fn widest(&self) -> f32 {
        self.names.keys().next_back().map_or(0.0, |&b| f32::from_bits(b))
    }

    fn widest_trailing(&self) -> f32 {
        self.trailing.keys().next_back().map_or(0.0, |&b| f32::from_bits(b))
    }

    fn most(&self) -> Option<f64> {
        self.most.keys().next_back().map(|x| x.approx_f64())
    }

    fn flags(&self) -> bool {
        self.art_rows > 0 || self.art_cols
    }
}

fn geometry(model: &MatrixModel, body: Rect, legend: &Legend, sums: &Sums, cx: &Ctx<'_>) -> Geo {
    let (widest, trailing) = (sums.widest(), sums.widest_trailing());
    let st = &cx.styles.heat_matrix;
    let spec = &model.spec.0;
    let width = fits(body.width());
    let legend_h = if legend.is_empty() { 0.0 } else { st.legend_height * legend::rows(legend, width, cx) as f32 };
    let top = (body.y0 + legend_h).min(body.y1);
    let band_h = if sums.group_cols { st.group_band_height } else { 0.0 };
    let flags = sums.flags();
    let names = width >= if spec.wide { st.wide_compact_below } else { st.compact_below };
    let flag_part = if flags { st.flag_w + st.flag_gap } else { 0.0 };
    let max_gutter = st.name_max_width.min((width * st.name_max_ratio).floor()).max(st.name_min_width);
    let gutter = if names {
        (flag_part + widest.ceil() + st.pad).min(max_gutter).max(flag_part + st.pad)
    } else {
        (if flags { st.flag_w } else { st.code_width }) + st.pad
    };
    let gutter = gutter.min(width);
    let margin_w = if spec.margin.is_some() && width >= st.margin_min_width { st.margin_width } else { 0.0 };
    let trailing_w = if trailing > 0.0 { trailing.ceil() + st.trailing_gap + st.pad } else { 0.0 };
    let column_names = spec.wide && names && fits(body.y1 - top) >= st.wide_column_names_min_height;
    let col_name_h = if column_names { st.wide_column_name_height } else { 0.0 };
    let col_head_h = if spec.wide { st.wide_column_head_height } else { st.column_head_height };
    let head_h = band_h + col_name_h + col_head_h;
    let grid_x0 = body.x0 + gutter;
    let grid_x1 = (body.x1 - margin_w).max(grid_x0);
    let grid_y0 = (top + head_h).min(body.y1);
    let grid_y1 = body.y1.max(grid_y0);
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
    let sample = cx.styles.frame.label_sample_count as usize;
    let row_name_room = fits(gutter - flag_part - st.pad);
    let row_name_style = cx.ty(st.name_font);
    let use_row_tags = if names {
        let row_indices: Vec<usize> = (0..model.rows.len()).collect();
        widget_core::fit::use_alt_for_group_with(
            &row_indices,
            sample,
            |&i| {
                let h = facts::row_head(model, i);
                if !h.name.look.is_missing() && h.short.is_some_and(|t| !t.is_empty()) { h.name.drawn.len() } else { 0 }
            },
            |&i| {
                let h = facts::row_head(model, i);
                if h.name.look.is_missing() || !h.short.is_some_and(|t| !t.is_empty()) {
                    return None;
                }
                let tab_room = if matches!(h.name.look, Look::Partial | Look::AtLeast) {
                    st.partial_tab_gap + cx.styles.table.partial_tab_w
                } else {
                    0.0
                };
                Some(cx.text.width(&h.name.drawn, &row_name_style) <= fits(row_name_room - tab_room))
            },
        )
    } else {
        false
    };
    let col_label_room = fits(cw - st.cell_gap);
    let col_head_style = cx.ty(st.head_font);
    let use_col_tags = if column_names {
        let col_indices: Vec<usize> = (0..model.columns.len()).collect();
        widget_core::fit::use_alt_for_group_with(
            &col_indices,
            sample,
            |&c| {
                let h = facts::column_head(model, c);
                if !h.name.look.is_missing() && h.short.is_some_and(|t| !t.is_empty()) { h.name.drawn.len() } else { 0 }
            },
            |&c| {
                let h = facts::column_head(model, c);
                if h.name.look.is_missing() || !h.short.is_some_and(|t| !t.is_empty()) {
                    return None;
                }
                Some(cx.text.width(&h.name.drawn, &col_head_style) <= col_label_room)
            },
        )
    } else {
        false
    };
    let extent_x = model.columns.len() as f32 * cw + trailing_w;
    let extent_y = model.rows.len() as f32 * ch;
    Geo {
        body,
        top,
        band_h,
        col_name_h,
        col_head_h,
        grid: Rect::new(grid_x0, grid_y0, grid_x1, grid_y1),
        margin: (margin_w > 0.0).then(|| Rect::new(grid_x1, grid_y0, body.x1, grid_y1)),
        legend: (legend_h > 0.0).then(|| Rect::new(body.x0, body.y0, body.x1, top)),
        cw,
        ch,
        gutter,
        names,
        flags,
        wide: spec.wide,
        column_names,
        use_row_tags,
        use_col_tags,
        trailing: trailing_w,
        extent_x,
        extent_y,
    }
}

fn legend_of(model: &MatrixModel, census: &Census, cx: &Ctx<'_>) -> Legend {
    let st = &cx.styles.heat_matrix;
    let spec = &model.spec.0;
    let mut entries: Vec<Entry> = spec
        .categories
        .iter()
        .map(|c| Entry { label: c.label.to_string(), look: c.paint.map_or(Sample::Fill(cx.ink(st.track_ground)), |p| Sample::Fill(p.resolve(cx.tokens))) })
        .collect();
    entries.extend(census.words.iter().filter(|w| !is_dash(w)).map(|w| Entry { label: w.to_string(), look: Sample::Fill(cx.ink(st.track_ground)) }));
    if let Some(own) = &spec.own {
        entries.push(Entry { label: own.to_string(), look: Sample::Outline(cx.ink(st.own_line)) });
    }
    let ramp = (census.span.known() || census.seen.missing || census.seen.partial || model.rows.is_empty()).then(|| legend::ramp_key(&census.span, &spec.scale.format));
    Legend { states: legend::states(&census.seen), ramp, unit: spec.scale.unit.as_deref().map(str::to_owned), entries }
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
        Said::Word(w) if is_dash(w) => (CellLook::Nothing, Shown::Exact),
        Said::Word(_) => (CellLook::Track, Shown::Exact),
        Said::Category(c) => (c.paint.map_or(CellLook::Track, |p| CellLook::Fill(p.resolve(cx.tokens))), Shown::Exact),
    }
}

fn cell_label(cf: &CellFacts<'_>, look: &CellLook, rect: Rect, m: &MatrixModel, census: &Census, cx: &Ctx<'_>) -> Option<(f32, ShapedText, Color)> {
    let st = &cx.styles.heat_matrix;
    if rect.width() < st.cell_text_min_width || rect.height() < st.cell_text_min_height {
        return None;
    }
    let max_w = fits(rect.width() - st.cell_text_pad);
    match (&cf.said, look) {
        (Said::Word(w), CellLook::Nothing) if is_dash(w) => {
            let t = cx.shape(w, st.head_font, Some(max_w));
            let tx = (rect.x0 + f32::midpoint(rect.width(), -t.width)).round();
            Some((tx, t, cx.ink(st.muted_ink)))
        }
        (Said::Figure(f), CellLook::Ramp { t, .. }) => {
            let (text, _) = legend::compact_text(f.value(), &m.spec.0.scale.format);
            let font = if rect.height() >= st.cell_font_min_height && cx.text.width(&text, &cx.ty(st.cell_font)) <= max_w {
                st.cell_font
            } else if cx.text.width(&text, &cx.ty(st.cell_compact_font)) <= max_w {
                st.cell_compact_font
            } else {
                return None;
            };
            let fill: Color = cx.tokens.ramp(legend::kind_of(census.span.ramp)).at(t.from).into();
            let ink = readable_on(fill, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark));
            let shaped = cx.shape(&text, font, None);
            let tx = (rect.x0 + f32::midpoint(rect.width(), -shaped.width)).round();
            Some((tx, shaped, ink))
        }
        _ => None,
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
    let mut x = g.body.x0;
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
    let partial_name = matches!(name_look, Look::Partial | Look::AtLeast);
    let tab_room = if partial_name { st.partial_tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
    let name_room = fits(name_right - x - tab_room);
    let name = if g.names {
        let tag = (!name_look.is_missing()).then_some(rf.head.short).flatten();
        let t = cx.fit_group_label(&rf.head.name.drawn, tag, g.use_row_tags, st.name_font, name_room);
        Some((x, t, ink))
    } else if g.flags && art.is_some() {
        None
    } else {
        let s = rf.head.short.map_or_else(|| rf.head.name.drawn.clone(), str::to_owned);
        let t = cx.fit_label(&s, st.name_font, name_room);
        Some((x, t, ink))
    };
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
        let nf = next_row.filter(|(n, _)| n.columns.position(&RowKey(column.clone())).is_some()).map(|(n, j)| facts::cell(n, j, &column));
        let (look, shown) = look_of(&cf, f.census, nf.as_ref().zip(f.next_census), cx);
        let x = c as f32 * g.cw;
        let rect = Rect::new(x + half, y + half, x + g.cw - half, y + g.ch - half);
        let label = cell_label(&cf, &look, rect, m, f.census, cx);
        let col_name = facts::column_head(m, c).name.drawn;
        cells.push(PlacedCell { column, rect, look, label, own: cf.own, shown, name: format!("{} → {col_name}", rf.head.name.drawn), printed: cf.printed(), spoken: cf.spoken() });
    }
    let trailing = rf.trailing.as_ref().map(|t| {
        let x = m.columns.len() as f32 * g.cw + st.trailing_gap;
        (x, cx.shape(&t.drawn, st.head_font, None), Shown::of(t.look))
    });
    let margin = g.margin.zip(rf.margin.as_ref()).map(|(r, fact)| {
        let rect = Rect::new(r.x0, y, r.x1, y + g.ch);
        let middle = f32::midpoint(y, y + g.ch);
        let fig_x1 = r.x1;
        let bar_x0 = r.x0 + st.margin_bar_inset;
        let bar_max = fits(fig_x1 - st.margin_figure_width - st.margin_gap - bar_x0);
        let shown = rf.margin_shown().unwrap_or(Shown::Missing);
        let bar_rect = |w: f32, h: f32| Rect::from_size(bar_x0, (middle - f32::midpoint(h, 0.0)).round(), w, h);
        let margin_drawn = match (&rf.cap, &m.spec.0.margin) {
            (None, Some(mg)) if fact.value().measured().is_some() => Some(legend::compact_text(fact.value(), &mg.format).0),
            _ => rf.margin_printed(),
        };
        let text = margin_drawn.map(|s| {
            let t = cx.shape(&s, st.margin_font, Some(st.margin_figure_width));
            (fig_x1 - t.width, t)
        });
        match (shown, fact.amount(), f.most) {
            (Shown::Missing | Shown::Withheld, ..) => PlacedMargin {
                rect,
                bar: None,
                hatch: (shown == Shown::Missing).then(|| bar_rect(bar_max, st.margin_hatch_height)),
                text: (shown == Shown::Withheld).then_some(text).flatten(),
                tab: None,
                shown,
            },
            (_, Some(a), Some(most)) if most > 0.0 => {
                let w = (bar_max * (a / most).clamp(0.0, 1.0) as f32).max(0.0);
                let partial = shown != Shown::Exact;
                PlacedMargin {
                    rect,
                    bar: (w > 0.0).then(|| bar_rect(w, st.margin_bar_height)),
                    hatch: partial.then(|| bar_rect(bar_max, st.margin_bar_height)),
                    tab: partial.then(|| text.as_ref().map_or(fig_x1, |(x, _)| *x) - st.partial_tab_gap - cx.styles.table.partial_tab_w),
                    text,
                    shown,
                }
            }
            _ => {
                let partial = shown != Shown::Exact;
                PlacedMargin {
                    rect,
                    bar: None,
                    hatch: partial.then(|| bar_rect(bar_max, st.margin_bar_height)),
                    tab: partial.then(|| text.as_ref().map_or(fig_x1, |(x, _)| *x) - st.partial_tab_gap - cx.styles.table.partial_tab_w),
                    text,
                    shown,
                }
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
    let head_y0 = geo.top + geo.band_h + geo.col_name_h;
    let (fw_base, fh_base) = if geo.wide { (st.wide_flag_w, st.wide_flag_h) } else { (st.flag_w, st.flag_h) };
    let mut out = Vec::new();
    for c in cols.0..cols.1 {
        let h = facts::column_head(model, c);
        let x = c as f32 * geo.cw;
        let paint = model.columns.column(col::PAINT).and_then(|p| model.columns.get(c, p)).and_then(|p| p.paint());
        let label = geo.column_names.then(|| {
            let tag = (!h.name.look.is_missing()).then_some(h.short).flatten();
            let t = cx.fit_group_label(&h.name.drawn, tag, geo.use_col_tags, st.head_font, fits(geo.cw - st.cell_gap));
            ((x + f32::midpoint(geo.cw, -t.width)).round(), t, cx.ink(st.muted_ink))
        });
        let art = h.art.filter(|_| geo.flags).map(|a| {
            let (w, fh) = (fw_base.min(geo.cw - st.cell_gap).max(0.0), fh_base.min(geo.col_head_h).max(0.0));
            let lift = if paint.is_some() { half } else { 0.0 };
            (Rect::from_size((x + f32::midpoint(geo.cw, -w)).round(), (head_y0 + f32::midpoint(geo.col_head_h, -fh) - lift).round(), w, fh), a.clone())
        });
        let code = (art.is_none() && !geo.column_names).then(|| {
            let s = h.short.map_or_else(|| h.name.drawn.clone(), str::to_owned);
            let t = cx.fit_label(&s, st.head_font, fits(geo.cw - st.cell_gap));
            let ink = if h.name.look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
            ((x + f32::midpoint(geo.cw, -t.width)).round(), t, ink)
        });
        let stripe = paint.map(|p| (Rect::new(x + half, geo.grid.y0 - half - st.stripe_width, x + geo.cw - half, geo.grid.y0 - half), p.resolve(cx.tokens)));
        out.push(PlacedColumn { key: h.key.0.clone(), x, label, art, code, stripe, name: h.name.spoken.clone() });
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
                    let t = cx.fit_label(&l, TypeRole::Label, fits(x1 - x0 - st.pad));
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

fn layout_from(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, HeatMatrix>>) -> MatrixLayout {
    let st = &cx.styles.heat_matrix;
    let mut previous = previous;
    let columns_same = previous.as_ref().is_some_and(|p| same_keys(&p.model.columns, &model.columns));
    let fresh = |m: &MatrixModel| (Sums::of(m, cx), false);
    let kept = previous.as_mut().map(|p| std::mem::take(&mut p.layout.sums));
    let (sums, held) = match (kept, previous.as_ref()) {
        (Some(s), Some(p)) if columns_same => s.moved(p.model, model, cx).unwrap_or_else(|| fresh(model)),
        _ => fresh(model),
    };
    let kept_next = previous.as_mut().and_then(|p| p.layout.next_sums.take());
    let (next_sums, next_held) = match next {
        Some(n) => {
            let from = kept_next.zip(previous.as_ref().and_then(|p| p.next)).filter(|(_, pn)| same_keys(&pn.columns, &n.columns));
            let moved = match from {
                Some((s, pn)) => s.moved(pn, n, cx),
                None if same_keys(&n.columns, &model.columns) => sums.clone().moved(model, n, cx).map(|(s, _)| (s, false)),
                None => None,
            };
            let (s, same) = moved.unwrap_or_else(|| fresh(n));
            (Some(s), same)
        }
        None => (None, previous.as_ref().is_some_and(|p| p.next.is_none())),
    };
    if held
        && next_held
        && columns_same
        && let Some(p) = previous.as_ref().filter(|p| {
            p.model.hour == model.hour
                && p.state == state
                && p.body == body
                && p.model.columns == model.columns
                && p.model.rows == model.rows
                && p.next.map(|n| (&n.columns, &n.rows)) == next.map(|n| (&n.columns, &n.rows))
        })
    {
        let _ = p;
        let mut l = previous.expect("a previous layout").layout;
        l.sums = sums;
        l.next_sums = next_sums;
        return l;
    }
    let prior = previous.map(|p| (p, held, next_held));
    let census = sums.tally.census(&model.spec.0.scale);
    let next_census = next.zip(next_sums.as_ref()).map(|(n, s)| s.tally.census(&n.spec.0.scale));
    let legend = legend_of(model, &census, cx);
    let geo = geometry(model, body, &legend, &sums, cx);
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
    let most = sums.most();
    let (columns, bands) = place_columns(model, &geo, cols, cx);
    let corner = model.spec.0.corner.as_ref().map(|c| (geo.body.x0, cx.fit_label(c, st.head_font, fits(geo.gutter - st.pad))));
    let margin_head = geo.margin.zip(model.spec.0.margin.as_ref()).map(|(r, mg)| {
        let t = cx.fit_label(&mg.header, st.head_font, fits(r.width() - st.pad));
        (r.x1 - t.width, t)
    });
    let legend_marks = geo.legend.map(|r| legend::place(&legend, r, st.legend_step_width, st.legend_ramp_radius, cx)).unwrap_or_default();
    let ctx = Context { geo, cols };
    let mut old: HashMap<RowKey, PlacedRow> = HashMap::new();
    let mut stamps = (Stamp::fresh(), Stamp::fresh(), Stamp::fresh());
    let mut keep_ctx = false;
    let mut prev_model = None;
    let mut prev_next = None;
    if let Some((p, held, next_held)) = prior {
        let pl = p.layout;
        let same_ctx = Context { geo: pl.geo, cols: pl.cols } == ctx && pl.census.span == census.span && pl.next_census.as_ref().map(|c| &c.span) == next_census.as_ref().map(|c| &c.span) && pl.most == most;
        keep_ctx = same_ctx && p.model.spec == model.spec && columns_same && pl.columns == columns;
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
            let next_columns = match (next, prev_next) {
                (Some(n), Some(pn)) => same_keys(&n.columns, &pn.columns),
                (None, None) => true,
                _ => false,
            };
            let next_same = next_columns && unchanged(next.and_then(|n| n.rows.position(key).map(|k| (&n.rows, k))), prev_next.and_then(|n| n.rows.position(key).map(|k| (&n.rows, k))), None);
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
        sums,
        next_sums,
    }
}

pub fn ramp_kind(layout: &MatrixLayout) -> RampKind {
    legend::kind_of(layout.census.span.ramp)
}
