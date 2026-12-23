use std::collections::BTreeMap;
use widget_core::hash::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Rect, ShapedText, Stamp, Tween};
use scene_style::RampKind;
use crate::breakdown::{Breakdown, BreakdownBuilder, BreakdownLayout, BreakdownModel, BreakdownState, Form, Piece, Size, Step, Who};
use widget_core::art::unshown;
use widget_core::ctx::readable_on;
use widget_core::legend_at::{self, LegendAt};
use widget_core::model::{Cell, RowKey, Table, Valid};
use widget_core::series::Dealt;
use widget_core::stamp::{row_stamp, unchanged};
use widget_core::{Art, Ctx, Family, ListState, Previous, Rows, Shown, TextValue, Value};

use crate::lanes::layout::Drag;
use crate::legend::{self, Entry, Legend, Sample};
use crate::matrix::facts::{self, CellFacts, Census, Said, Tally};
use crate::matrix::family::HeatMatrix;
use crate::matrix::model::{MCell, MatrixModel, Part, col};

const BLANK_VALUE: &str = "";
pub const PAIR: &str = "pair";

fn is_dash(w: &str) -> bool {
    w == BLANK_VALUE
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MatrixTarget {
    Row(RowKey),
    Cell(RowKey, Arc<str>),
    Margin(RowKey),
    Column(Arc<str>),
    Part(Piece),
    Legend(Arc<str>),
}

impl MatrixTarget {
    pub fn row(&self) -> Option<&RowKey> {
        match self {
            MatrixTarget::Row(k) | MatrixTarget::Cell(k, _) | MatrixTarget::Margin(k) => Some(k),
            MatrixTarget::Column(_) | MatrixTarget::Part(_) | MatrixTarget::Legend(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dragging {
    pub across: bool,
    pub drag: Drag,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixState {
    pub list: ListState<MatrixTarget>,
    pub scroll_x: f32,
    pub drag: Option<Dragging>,
    pub order: Option<Vec<RowKey>>,
    pub drill: Option<(RowKey, Arc<str>)>,
    pub root: bool,
    pub parts: BreakdownState,
    pub legend_open: bool,
    pub expanded: bool,
}

impl MatrixState {
    fn draws_as(&self, other: &Self) -> bool {
        self.list.draws_as(&other.list) && self.scroll_x == other.scroll_x && self.drag == other.drag && self.order == other.order && self.drill == other.drill && self.root == other.root && self.parts == other.parts && self.legend_open == other.legend_open && self.expanded == other.expanded
    }
}

impl MatrixState {
    pub fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.drag.moved)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellLook {
    Ramp { t: Tween<f32> },
    Missing,
    Fill(Color),
    Track,
    Empty,
    Own,
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCell {
    pub column: Arc<str>,
    pub rect: Rect,
    pub look: CellLook,
    pub label: Option<(f32, ShapedText, Color)>,
    pub drills: bool,
    pub partial: bool,
    pub shown: Shown,
    pub name: String,
    pub printed: String,
    pub spoken: String,
    pub said: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedMargin {
    pub text: Option<(f32, ShapedText)>,
    pub rest: Option<(f32, ShapedText)>,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedRow {
    pub index: usize,
    pub key: RowKey,
    pub y: f32,
    pub held: bool,
    pub art: Option<(Rect, Art)>,
    pub name: Option<(f32, ShapedText, Color)>,
    pub name_shown: Shown,
    pub art_unshown: Option<Arc<str>>,
    pub cells: Vec<PlacedCell>,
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
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Geo {
    pub body: Rect,
    pub size: Option<Size>,
    pub legend: Option<(Rect, LegendAt)>,
    pub top: f32,
    pub grid: Rect,
    pub margin: Option<Rect>,
    pub rest: f32,
    pub margin_compact: bool,
    pub narrow_figures: bool,
    pub cw: f32,
    pub ch: f32,
    pub min_row_height: f32,
    pub gutter: f32,
    pub flags: bool,
    pub names: widget_core::ctx::FlagSet,
    pub column_flag: Option<(f32, f32)>,
    pub extent_x: f32,
    pub extent_y: f32,
    pub natural: widget_core::natural::Natural,
}

#[derive(Clone, Debug)]
pub struct Drilled {
    pub model: Valid<BreakdownModel>,
    pub layout: BreakdownLayout,
}

#[derive(Clone, Debug)]
pub struct MatrixLayout {
    pub geo: Geo,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub whole: f32,
    pub cols: (usize, usize),
    pub compact: Vec<bool>,
    pub form: Option<widget_core::format::Shared>,
    pub rows_window: (usize, usize),
    pub census: Census,
    pub next_census: Option<Census>,
    pub legend: Legend,
    pub legend_marks: legend::Placed,
    pub margin_head: Option<(f32, ShapedText)>,
    pub rest_head: Option<(f32, ShapedText)>,
    pub axes: Vec<(f32, ShapedText)>,
    pub columns: Vec<PlacedColumn>,
    pub visible: Vec<PlacedRow>,
    pub chrome: Stamp,
    pub heads: Stamp,
    pub overlay: Stamp,
    pub sums: Sums,
    pub next_sums: Option<Sums>,
    pub shown: Option<Arc<MatrixModel>>,
    pub order: Vec<RowKey>,
    pub entered_rows: widget_core::hash::HashSet<RowKey>,
    pub entered_columns: widget_core::hash::HashSet<Arc<str>>,
    pub grow: Option<Rect>,
    pub shrink: Option<(RowKey, Arc<str>, Rect)>,
    pub drilled: Option<Box<Drilled>>,
    pub squared: Option<u32>,
}

impl MatrixLayout {
    pub fn model<'a>(&'a self, model: &'a MatrixModel) -> &'a MatrixModel {
        self.shown.as_deref().unwrap_or(model)
    }

    pub fn rows<'a>(&'a self, model: &'a MatrixModel) -> MatrixRows<'a> {
        MatrixRows { model: self.model(model), layout: self }
    }

    pub fn placed(&self, key: &RowKey) -> Option<&PlacedRow> {
        self.visible.iter().find(|p| &p.key == key)
    }

    pub(crate) fn row_top(&self, model: &MatrixModel, row: &RowKey) -> Option<f32> {
        self.placed(row).map(|p| p.y).or_else(|| Some(self.model(model).rows.position(row)? as f32 * self.geo.ch))
    }

    pub(crate) fn column_left(&self, model: &MatrixModel, column: &str) -> Option<f32> {
        self.columns.iter().find(|c| &*c.key == column).map(|c| c.x).or_else(|| Some(self.model(model).columns.position(&RowKey::from(column))? as f32 * self.geo.cw))
    }

    fn row_y(&self, model: &MatrixModel, row: &RowKey) -> Option<f32> {
        Some(self.geo.grid.y0 - self.scroll_y + self.row_top(model, row)?)
    }

    fn column_x(&self, model: &MatrixModel, column: &str) -> Option<f32> {
        Some(self.geo.grid.x0 - self.scroll_x + self.column_left(model, column)?)
    }

    pub fn cell_rect(&self, model: &MatrixModel, row: &RowKey, column: &str) -> Option<Rect> {
        let (x, y) = (self.column_x(model, column)?, self.row_y(model, row)?);
        Some(Rect::new(x, y, x + self.geo.cw, y + self.geo.ch))
    }

    pub fn head_rect(&self, model: &MatrixModel, row: &RowKey) -> Option<Rect> {
        let y = self.row_y(model, row)?;
        Some(Rect::new(self.geo.body.x0, y, self.geo.grid.x0, y + self.geo.ch))
    }

    pub(crate) fn margin_rect(&self, model: &MatrixModel, row: &RowKey) -> Option<Rect> {
        let head = self.head_rect(model, row)?;
        let m = self.geo.margin?;
        Some(Rect::new(m.x0, head.y0, m.x1, head.y1))
    }

    pub(crate) fn margin_head_rect(&self) -> Option<Rect> {
        let margin = self.geo.margin?;
        Some(Rect::new(margin.x0, self.geo.top, margin.x1, margin.y0))
    }

    pub(crate) fn column_rect(&self, model: &MatrixModel, column: &str) -> Option<Rect> {
        let x = self.column_x(model, column)?;
        Some(Rect::new(x, self.geo.top, x + self.geo.cw, self.geo.grid.y0))
    }

    pub fn shown_keys(&self) -> &[RowKey] {
        &self.order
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
            MatrixTarget::Legend(_) => self.model.rows.len().checked_sub(1),
            MatrixTarget::Part(_) => None,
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

    fn band(&self, y: f32) -> (f32, f32) {
        widget_core::list::pitch_band(self.layout.geo.ch, self.layout.geo.extent_y, y)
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

fn same_keys(a: &Table<Cell>, b: &Table<Cell>) -> bool {
    a.columns() == b.columns() && a.len() == b.len() && a.rows().iter().zip(b.rows()).all(|(x, y)| Arc::ptr_eq(&x.key.0, &y.key.0) || x.key == y.key)
}

fn has_art<C>(t: &Table<C>, base: impl Fn(&C) -> &Cell) -> bool {
    let Some(a) = t.column(col::ART) else { return false };
    t.rows().iter().any(|r| r.cells.get(a).is_some_and(|c| base(c).art().is_some()))
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sums {
    pub tally: Tally,
    art_rows: usize,
    names: BTreeMap<u32, usize>,
    margins: BTreeMap<u32, usize>,
    margins_full: BTreeMap<u32, usize>,
    rests: BTreeMap<u32, usize>,
    rests_full: BTreeMap<u32, usize>,
    rested: usize,
    art_cols: bool,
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

#[inline]
fn decimal_digits(n: u128) -> u32 {
    n.checked_ilog10().map_or(1, |d| d + 1)
}

pub fn figure(v: &Value, format: &widget_core::Format, compact: bool, cx: &Ctx<'_>) -> String {
    let short = match (format, v.measured()) {
        (widget_core::Format::Number(n), Some(x)) if n.percent == widget_core::format::Percent::No => {
            let digits = decimal_digits(x.trunc().unsigned_abs());
            let keep = u8::try_from(cx.styles.heat_matrix.figure_digits.saturating_sub(digits)).unwrap_or(u8::MAX);
            widget_core::Format::Number(widget_core::NumberFormat { decimals: keep.min(n.decimals), fixed: false, ..n.clone() })
        }
        _ => format.clone(),
    };
    if compact || v.measured().is_none() {
        return legend::compact_text(v, &short).0;
    }
    widget_core::format::format_value(v, &short, &widget_core::format::FormatOptions::default()).map_or_else(|_| legend::compact_text(v, &short).0, |f| f.drawn)
}

pub(crate) fn rest_text(m: &MatrixModel, i: usize, compact: bool, cx: &Ctx<'_>) -> Option<(String, bool)> {
    let mg = m.spec.0.margin.as_ref()?;
    facts::rest_of(m, i).map(|v| (figure(&v, &mg.format, compact, cx), !v.is_zero()))
}

pub(crate) fn margin_text(m: &MatrixModel, i: usize, compact: bool, cx: &Ctx<'_>) -> Option<String> {
    let mg = m.spec.0.margin.as_ref()?;
    let base = |name: &str| m.rows.column(name).and_then(|c| m.rows.get(i, c)).map(MCell::base);
    if let Some(text) = base(col::TRAILING).and_then(Cell::text) {
        if let TextValue::NotApplicable(_) = text {
            return Some(widget_core::missing::BLANK_VALUE.to_owned());
        }
        return Some(facts::name_of(text).drawn);
    }
    let missing_margin;
    let margin_val = match base(col::MARGIN).and_then(Cell::value) {
        Some(v) => v,
        None => {
            missing_margin = Value::NotRecorded(widget_core::value::Reason::new(crate::matrix::model::NO_ENTRY).expect("a fixed reason"));
            &missing_margin
        }
    };
    match base(col::CAP).and_then(Cell::value) {
        Some(cap) => Some(format!("{} / {}", figure(margin_val, &mg.format, compact, cx), figure(cap, &mg.format, compact, cx))),
        None => Some(figure(margin_val, &mg.format, compact, cx)),
    }
}

#[derive(Clone, Copy)]
struct HeadMeasure {
    has_art: bool,
    name_bits: u32,
    margin_bits: Option<u32>,
    margin_full_bits: Option<u32>,
}

fn measure_head(
    m: &MatrixModel,
    i: usize,
    cx: &Ctx<'_>,
    margin_width_cache: &mut HashMap<String, u32>,
) -> HeadMeasure {
    let st = &cx.styles.heat_matrix;
    let base = |name: &str| m.rows.column(name).and_then(|c| m.rows.get(i, c)).map(MCell::base);
    let has_art = base(col::ART).is_some_and(|c| c.art().is_some());
    let name_bits = cx.text.width(&facts::row_head(m, i).name.drawn, &cx.ty(st.name_font)).max(0.0).to_bits();
    let margin_font = cx.ty(st.margin_font);
    let margin_bits = margin_text(m, i, true, cx).map(|t| {
        *margin_width_cache
            .entry(t)
            .or_insert_with_key(|k| cx.text.width(k, &margin_font).max(0.0).to_bits())
    });
    let margin_full_bits = margin_text(m, i, false, cx).map(|t| {
        *margin_width_cache
            .entry(t)
            .or_insert_with_key(|k| cx.text.width(k, &margin_font).max(0.0).to_bits())
    });
    HeadMeasure { has_art, name_bits, margin_bits, margin_full_bits }
}

impl Sums {
    fn of(model: &MatrixModel, cx: &Ctx<'_>) -> Sums {
        let mut s = Sums { tally: Tally::default(), art_rows: 0, names: BTreeMap::new(), margins: BTreeMap::new(), margins_full: BTreeMap::new(), rests: BTreeMap::new(), rests_full: BTreeMap::new(), rested: 0, art_cols: has_art(&model.columns, |c| c) };
        let mut margin_cache: HashMap<String, u32> = HashMap::default();
        for i in 0..model.rows.len() {
            s.tally.row(model, i, true);
            let hm = measure_head(model, i, cx, &mut margin_cache);
            s.add_head_measure(hm);
            s.rest_cached(model, i, cx, &mut margin_cache);
        }
        s
    }

    fn of_squared(
        model: &MatrixModel,
        cx: &Ctx<'_>,
        heads: &mut HashMap<RowKey, HeadMeasure>,
        margin_cache: &mut HashMap<String, u32>,
    ) -> Sums {
        let mut s = Sums { tally: Tally::default(), art_rows: 0, names: BTreeMap::new(), margins: BTreeMap::new(), margins_full: BTreeMap::new(), rests: BTreeMap::new(), rests_full: BTreeMap::new(), rested: 0, art_cols: has_art(&model.columns, |c| c) };
        for i in 0..model.rows.len() {
            s.tally.row(model, i, true);
            let key = &model.rows.rows()[i].key;
            let hm = match heads.get(key) {
                Some(&cached) => cached,
                None => {
                    let measured = measure_head(model, i, cx, margin_cache);
                    heads.insert(key.clone(), measured);
                    measured
                }
            };
            s.add_head_measure(hm);
            s.rest_cached(model, i, cx, margin_cache);
        }
        s
    }

    fn add_head_measure(&mut self, hm: HeadMeasure) {
        if hm.has_art {
            self.art_rows += 1;
        }
        bump(&mut self.names, hm.name_bits, true);
        if let Some(b) = hm.margin_bits {
            bump(&mut self.margins, b, true);
        }
        if let Some(b) = hm.margin_full_bits {
            bump(&mut self.margins_full, b, true);
        }
    }

    fn rest_cached(&mut self, m: &MatrixModel, i: usize, cx: &Ctx<'_>, width_cache: &mut HashMap<String, u32>) {
        let Some(mg) = m.spec.0.margin.as_ref() else { return };
        let Some(v) = facts::rest_of(m, i) else { return };
        let font = cx.ty(cx.styles.heat_matrix.margin_font);
        let t_compact = figure(&v, &mg.format, true, cx);
        let w_compact = *width_cache
            .entry(t_compact)
            .or_insert_with_key(|k| cx.text.width(k, &font).max(0.0).to_bits());
        bump(&mut self.rests, w_compact, true);
        if !v.is_zero() {
            self.rested += 1;
        }
        let t_full = figure(&v, &mg.format, false, cx);
        let w_full = *width_cache
            .entry(t_full)
            .or_insert_with_key(|k| cx.text.width(k, &font).max(0.0).to_bits());
        bump(&mut self.rests_full, w_full, true);
    }

    fn rest(&mut self, m: &MatrixModel, i: usize, add: bool, cx: &Ctx<'_>) {
        let Some(mg) = m.spec.0.margin.as_ref() else { return };
        let Some(v) = facts::rest_of(m, i) else { return };
        let font = cx.ty(cx.styles.heat_matrix.margin_font);
        let t_compact = figure(&v, &mg.format, true, cx);
        bump(&mut self.rests, cx.text.width(&t_compact, &font).max(0.0).to_bits(), add);
        if !v.is_zero() {
            self.rested = if add { self.rested + 1 } else { self.rested.saturating_sub(1) };
        }
        let t_full = figure(&v, &mg.format, false, cx);
        bump(&mut self.rests_full, cx.text.width(&t_full, &font).max(0.0).to_bits(), add);
    }

    fn head(&mut self, m: &MatrixModel, i: usize, add: bool, cx: &Ctx<'_>) {
        let st = &cx.styles.heat_matrix;
        let base = |name: &str| m.rows.column(name).and_then(|c| m.rows.get(i, c)).map(MCell::base);
        if base(col::ART).is_some_and(|c| c.art().is_some()) {
            self.art_rows = if add { self.art_rows + 1 } else { self.art_rows.saturating_sub(1) };
        }
        let name = cx.text.width(&facts::row_head(m, i).name.drawn, &cx.ty(st.name_font));
        bump(&mut self.names, name.max(0.0).to_bits(), add);
        if let Some(t) = margin_text(m, i, true, cx) {
            bump(&mut self.margins, cx.text.width(&t, &cx.ty(st.margin_font)).max(0.0).to_bits(), add);
        }
        if let Some(t) = margin_text(m, i, false, cx) {
            bump(&mut self.margins_full, cx.text.width(&t, &cx.ty(st.margin_font)).max(0.0).to_bits(), add);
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
            let (cells_kept, heads_kept) = (kept(x, y, &cells), kept(x, y, &heads));
            if !cells_kept {
                self.tally.row(pm, i, false);
                self.tally.row(m, i, true);
            }
            if !heads_kept {
                self.head(pm, i, false, cx);
                self.head(m, i, true, cx);
            }
            if !(cells_kept && heads_kept) {
                same = false;
                self.rest(pm, i, false, cx);
                self.rest(m, i, true, cx);
            }
        }
        self.art_cols = has_art(&m.columns, |c| c);
        Some((self, same))
    }

    fn widest(map: &BTreeMap<u32, usize>) -> f32 {
        map.keys().next_back().map_or(0.0, |&b| f32::from_bits(b))
    }

    fn flags(&self) -> bool {
        self.art_rows > 0 || self.art_cols
    }
}

fn name_width(size: Size, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.heat_matrix;
    match size {
        Size::Wide => st.name_width,
        Size::Medium => st.name_width_medium,
        Size::Compressed => st.name_width_compressed,
        Size::Tiny => st.name_width_tiny,
    }
}

fn geometry(model: &MatrixModel, body: Rect, legend: &Legend, sums: &Sums, expanded: bool, cx: &Ctx<'_>) -> (Geo, legend::Placed) {
    let st = &cx.styles.heat_matrix;
    let spec = &model.spec.0;
    let size = Size::breakdown(body, cx);
    let wide = size == Size::Wide;
    let max_lines = widget_core::paint::legend_lines(LegendAt::Top, body.height(), cx);
    let (legend_at, mut plot) = if legend.is_empty() {
        (None, body)
    } else {
        let lines = legend::lines(legend, fits(body.width()), max_lines, st.legend_step_width, cx);
        let split = legend_at::split(body, spec.legend, wide, cx.styles.legend.row_height * lines as f32, cx.styles.legend.side_width, st.pad);
        (Some((split.legend, split.at)), split.plot)
    };
    let legend_marks = match legend_at {
        Some((r, LegendAt::Side)) => legend::place_column(legend, r, cx.styles.legend.row_height, st.legend_step_width, st.legend_ramp_radius, cx),
        Some((r, _)) => legend::place(legend, r, max_lines, st.legend_step_width, st.legend_ramp_radius, cx),
        None => legend::Placed::default(),
    };
    let tiny = size == Size::Tiny;
    if spec.followed.is_some() {
        plot.x0 = (plot.x0 + st.selected_edge + st.head_gap).min(plot.x1);
    }
    let flags = sums.flags() && !tiny;
    let flag_part = if flags { st.flag_w + st.flag_gap } else { 0.0 };
    let captions = spec.axes.as_ref().map_or(0.0, |a| cx.text.width(&a.rows, &cx.ty(st.head_font)) + st.margin_gap + cx.text.width(&format!("{} \u{2192}", a.columns), &cx.ty(st.head_font)) + st.head_gap);
    let wanted = (flag_part + Sums::widest(&sums.names).ceil() + st.pad).max(captions.ceil());
    let flagged = |i: usize| model.rows.column(col::ART).and_then(|c| model.rows.get(i, c)).map(MCell::base).and_then(|c| c.art()).is_some_and(widget_core::Art::is_flag);
    let all_flagged = flags && !model.rows.is_empty() && (0..model.rows.len()).all(flagged);
    let heads: Vec<(String, bool)> = (0..model.rows.len()).map(|i| (facts::row_head(model, i).name.drawn, flagged(i))).collect();
    let max_all_least = if all_flagged && cx.names {
        let refs: Vec<&str> = heads.iter().map(|(name, _)| name.as_str()).collect();
        let least = widget_core::ctx::unique_ends(refs.iter().copied());
        let sample_limit = (cx.styles.frame.label_sample_count as usize).max(1);
        let mut candidates: Vec<(&str, usize)> = refs
            .iter()
            .zip(least)
            .filter_map(|(&name, end)| (!name.is_empty()).then_some((name, end)))
            .collect();
        if candidates.len() > sample_limit {
            candidates.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            candidates.dedup();
            candidates.truncate(sample_limit);
        }
        candidates
            .into_iter()
            .map(|(name, end)| cx.least_width(name, end, st.name_font))
            .fold(0.0f32, f32::max)
    } else {
        0.0
    };
    let named_in = |gutter: f32| cx.names && max_all_least <= fits(gutter - flag_part - st.pad);
    let headed = |gutter: f32| if all_flagged && !named_in(gutter) { (st.flag_w + st.head_gap).min(gutter) } else { gutter };
    let minimum = if all_flagged { st.flag_w + st.head_gap } else { name_width(size, cx) };
    let cols = model.columns.len().max(1) as f32;
    let mut least_cell = figure_need(model, sums, false, cx);
    let widths = |full: bool, rest_head: Option<&str>| {
        let Some(margin) = spec.margin.as_ref().filter(|_| !tiny) else { return (0.0, 0.0) };
        let width = |head: &str, values: &BTreeMap<u32, usize>| Sums::widest(values).max(cx.text.width(head, &cx.ty(st.head_font))).ceil() + st.margin_gap;
        let (values, rests) = if full { (&sums.margins_full, &sums.rests_full) } else { (&sums.margins, &sums.rests) };
        let rest = rest_head.map_or(0.0, |h| width(h, rests));
        (width(&margin.header, values) + rest, rest)
    };
    let rest_head = spec.margin.as_ref().and_then(|m| m.rest.as_deref()).filter(|_| sums.rested > 0);
    let rest_head = rest_head.filter(|_| cols * least_cell <= plot.width() - widths(false, rest_head).0 - minimum.min(wanted));
    let margin_width = |full: bool| widths(full, rest_head);
    let least = margin_width(false);
    let least_margin = least.0;
    let can_shorten = spec.scale.format == widget_core::Format::Integer || (legend_marks.ramp && spec.scale.format == widget_core::Format::WholePercent);
    let narrow_figures = can_shorten && cols * least_cell > plot.width() - least_margin - minimum.min(wanted);
    if narrow_figures {
        least_cell = figure_need(model, sums, true, cx);
    }
    let free = fits(plot.width() - least_margin - cols * least_cell);
    let gutter = headed(wanted.min(minimum.max(free)).min(fits(plot.width())));
    let margin_of = |most: f32| {
        let compact = Sums::widest(&sums.margins_full) > most || rest_head.is_some() && Sums::widest(&sums.rests_full) > most;
        (compact, if compact { least } else { margin_width(true) })
    };
    let grid_y0 = (plot.y0 + st.column_head_height).min(plot.y1);
    let grid_y1 = plot.y1.max(grid_y0);
    let lines = model.rows.len() as f32;
    let across = |gutter: f32, margin_w: f32| (fits((plot.x1 - margin_w).max(plot.x0 + gutter) - plot.x0 - gutter) / cols).floor();
    let roomy_raw = wanted.min(st.name_grow_width).min(fits(plot.width())).max(gutter);
    let roomy_gutter = if (roomy_raw - gutter).abs() <= f32::EPSILON { gutter } else { headed(roomy_raw) };
    let roomy_margin = margin_of(st.cell_grow_max.max(st.margin_max_width));
    let roomy = wide && across(roomy_gutter, roomy_margin.1.0) > st.cell_max;
    let margin = margin_of(st.margin_max_width);
    let (gutter, (margin_compact, (margin_w, rest_w))) = if roomy {
        (roomy_gutter, roomy_margin)
    } else if margin.1.0 > least_margin && across(gutter, margin.1.0) < least_cell {
        (gutter, (true, least))
    } else {
        (gutter, margin)
    };
    let natural = widget_core::natural::Natural::size(
        (plot.x0 - body.x0 + roomy_gutter + cols * if wide { st.cell_grow_max.max(st.cell_max) } else { st.cell_max } + roomy_margin.1.0).max(st.wide_min - cx.styles.frame.body_pad_x - cx.styles.frame.body_pad_x),
        body.height() - plot.height() + st.column_head_height + lines * st.row_height,
    );
    let grid_x0 = plot.x0 + gutter;
    let room_x1 = (plot.x1 - margin_w).max(grid_x0);
    let cell_max = if roomy { st.cell_grow_max.max(st.cell_max) } else { st.cell_max };
    let cw = clamp(across(gutter, margin_w), least_cell, cell_max.max(least_cell));
    let row_height = if expanded && lines > 0.0 {
        let available = ((grid_y1 - grid_y0) / lines).floor();
        available.min(cw).min(st.cell_max).max(st.row_height)
    } else {
        st.row_height
    };
    let ch = widget_core::list::whole(row_height);
    let whole_columns = if cw > 0.0 { ((room_x1 - grid_x0) / cw).floor().max(1.0) * cw } else { room_x1 - grid_x0 };
    let columns_width = model.columns.len() as f32 * cw;
    let grid_x1 = grid_x0 + columns_width.min(whole_columns);
    let ch = ch - widget_core::list::pitch(ch, lines * ch, fits(grid_y1 - grid_y0)).tighten(0.0, cx.styles.frame.row_tighten);
    let shown = (fits(grid_y1 - grid_y0) / ch).floor();
    let grid_y1 = (grid_y0 + shown.min(lines) * ch).min(grid_y1);
    let column_flag = (sums.flags() && cw - st.cell_gap >= st.flag_min_width).then(|| {
        let w = (cw - st.cell_gap - st.cell_gap).min(st.flag_w);
        (w, w * st.flag_h / st.flag_w.max(1.0))
    });
    let grid = Rect::new(grid_x0, grid_y0, grid_x1, grid_y1);
    let geo = Geo {
        body,
        size: Some(size),
        legend: legend_at,
        top: plot.y0,
        grid,
        margin: (margin_w > 0.0).then(|| Rect::new(grid_x1, grid_y0, grid_x1 + margin_w, grid_y1)),
        rest: rest_w,
        margin_compact,
        narrow_figures,
        cw,
        ch,
        min_row_height: ch.min(widget_core::list::whole(st.row_height)),
        gutter,
        flags,
        names: {
            let room = fits(gutter - st.pad - st.flag_w - st.flag_gap);
            if all_flagged {
                widget_core::ctx::FlagSet::all(cx.names && max_all_least <= room)
            } else {
                cx.flag_set(heads.iter().filter(|(_, flagged)| *flagged).map(|(name, _)| (name.as_str(), room)), st.name_font)
            }
        },
        column_flag,
        extent_x: if columns_width <= whole_columns { grid.width() } else { columns_width },
        extent_y: if lines <= shown { grid.height() } else { lines * ch },
        natural,
    };
    (geo, legend_marks)
}

fn axis_words(m: &MatrixModel, g: &Geo, cx: &Ctx<'_>) -> Vec<(f32, ShapedText)> {
    let st = &cx.styles.heat_matrix;
    let Some(axes) = m.spec.0.axes.as_ref() else { return Vec::new() };
    let room = fits(g.gutter - st.head_gap);
    let rows = cx.shape(&axes.rows, st.head_font, None);
    let columns = cx.shape(&format!("{} \u{2192}", axes.columns), st.head_font, None);
    let right = g.grid.x0 - st.head_gap - columns.width;
    if rows.width + st.margin_gap + columns.width <= room {
        vec![(g.grid.x0 - g.gutter, rows), (right, columns)]
    } else if columns.width <= room {
        vec![(right, columns)]
    } else {
        Vec::new()
    }
}

fn cell_figure(v: &Value, format: &widget_core::Format, compact: bool, narrow: bool, cx: &Ctx<'_>) -> String {
    if narrow && compact && *format == widget_core::Format::Integer
        && let Some(count) = v.measured().and_then(widget_core::format::narrow_count)
    {
        return count;
    }
    let mut text = figure(v, format, compact, cx);
    if narrow && *format == widget_core::Format::WholePercent && text.ends_with('%') {
        text.pop();
    }
    text
}

fn cell_padding(narrow: bool, cx: &Ctx<'_>) -> f32 {
    let pad = cx.styles.heat_matrix.cell_text_pad;
    if narrow { f32::midpoint(pad, 0.0) } else { pad }
}

fn figure_need(model: &MatrixModel, sums: &Sums, narrow: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.heat_matrix;
    let font = cx.ty(st.cell_compact_font);
    let scale = &model.spec.0.scale;
    let signed = |k: widget_core::Fixed| match scale.ramp {
        crate::Ramp::Diverging => [scale.midpoint.checked_add(k).ok(), scale.midpoint.checked_sub(k).ok()],
        crate::Ramp::Sequential | crate::Ramp::Status => [Some(k), None],
    };
    let width = |x: widget_core::Fixed| cx.text.width(&cell_figure(&Value::known(x), &scale.format, true, narrow, cx), &font);
    let widest = widget_core::fixed::decade_ends(sums.tally.measured()).into_iter().flat_map(signed).flatten().map(width).fold(0.0, f32::max);
    (widest + cell_padding(narrow, cx) + st.cell_gap).ceil().max(st.cell_text_min_width + st.cell_gap)
}

fn self_shown(model: &MatrixModel) -> bool {
    model.rows.rows().iter().any(|r| model.columns.position(&r.key).is_some())
}

fn legend_of(model: &MatrixModel, census: &Census, series: &Dealt<Arc<str>>, cx: &Ctx<'_>) -> Legend {
    let st = &cx.styles.heat_matrix;
    let spec = &model.spec.0;
    let mut entries: Vec<Entry> = spec
        .categories
        .iter()
        .map(|c| {
            let look = Sample::Fill(legend::category_colour(c, series, cx).unwrap_or_else(|| cx.ink(st.track_ground)));
            Entry { label: c.label.to_string(), art: c.art.clone(), look, id: Some(c.key.clone()), hidden: widget_core::legend_toggle::is_hidden(&spec.hidden, &c.key) }
        })
        .collect();
    entries.extend(census.words.iter().filter(|w| !is_dash(w)).map(|w| Entry::key(w, Sample::Fill(cx.ink(st.track_ground)))));
    if self_shown(model) {
        entries.push(Entry::key(facts::OWN, Sample::Own));
    }
    if census.none {
        entries.push(Entry::key(facts::NONE, Sample::Fill(cx.ink(st.blank_ground))));
    }
    let ramp = (census.span.known() || census.seen.missing || census.seen.partial || model.rows.is_empty()).then(|| legend::ramp_key(&census.span, &spec.scale.format, None));
    let unit = ramp.as_ref().and(spec.scale.unit.as_deref()).map(str::to_owned);
    Legend { states: legend::states(&census.seen, false), ramp, unit, entries, states_last: false, open: false }
}

fn look_of(cell: &CellFacts<'_>, hidden: &[Arc<str>], now: &Census, next: Option<(&CellFacts<'_>, &Census)>, series: &Dealt<Arc<str>>, cx: &Ctx<'_>) -> (CellLook, Shown) {
    if cell.own {
        return (CellLook::Own, Shown::Exact);
    }
    if matches!(&cell.said, Said::Category(c) if widget_core::legend_toggle::is_hidden(hidden, &c.key)) {
        return (CellLook::Empty, Shown::Exact);
    }
    if cell.empty {
        let shown = match &cell.said {
            Said::Figure(f) => Shown::of(f.text().look),
            _ => Shown::Exact,
        };
        return (CellLook::Empty, shown);
    }
    match &cell.said {
        Said::Figure(f) => {
            let shown = Shown::of(f.text().look);
            let at = |c: &Census, f: &widget_core::Fact<'_>| f.value().measured().and_then(|v| c.span.position(v));
            let t = at(now, f);
            match (shown, t) {
                (Shown::Exact, Some(t)) => {
                    let to = next.and_then(|(n, c)| match &n.said {
                        Said::Figure(g) if !n.own && !n.empty && Shown::of(g.text().look) == Shown::Exact && c.span.ramp == now.span.ramp => at(c, g),
                        _ => None,
                    });
                    (CellLook::Ramp { t: Tween::new(t, to.unwrap_or(t)) }, shown)
                }
                (Shown::Withheld, _) => (CellLook::Nothing, Shown::Withheld),
                _ => (CellLook::Missing, Shown::Missing),
            }
        }
        Said::Word(w) if is_dash(w) => (CellLook::Nothing, Shown::Exact),
        Said::Word(_) => (CellLook::Track, Shown::Exact),
        Said::Category(c) => (legend::category_colour(c, series, cx).map_or(CellLook::Track, CellLook::Fill), Shown::Exact),
    }
}

fn full_fits(m: &MatrixModel, rows: (usize, usize), column: &str, cw: f32, cx: &Ctx<'_>) -> bool {
    let st = &cx.styles.heat_matrix;
    let room = fits(cw - st.cell_gap - st.cell_text_pad);
    let ramp = m.spec.0.scale.ramp;
    let format = &m.spec.0.scale.format;
    let font = cx.ty(st.cell_font);
    (rows.0..rows.1).all(|i| {
        if m.rows.rows()[i].key.as_str() == column {
            return true;
        }
        match facts::entry_of(m, i, column) {
            crate::matrix::model::Entry::Value(v) if !(ramp != crate::Ramp::Diverging && v.is_zero()) && v.measured().is_some() => {
                cx.text.width(&figure(v, format, false, cx), &font) <= room
            }
            _ => true,
        }
    })
}

pub(super) fn cell_opacity(ramp: crate::Ramp, cx: &Ctx<'_>) -> f32 {
    if ramp == crate::Ramp::Diverging { cx.styles.heat_matrix.diverging_opacity } else { 1.0 }
}

fn cell_label(cf: &CellFacts<'_>, look: &CellLook, rect: Rect, frame: &Frame<'_>, compact: bool, cx: &Ctx<'_>) -> Option<((f32, ShapedText, Color), String)> {
    let st = &cx.styles.heat_matrix;
    if rect.width() < st.cell_text_min_width || rect.height() < st.cell_text_min_height {
        return None;
    }
    let max_w = fits(rect.width() - cell_padding(frame.geo.narrow_figures, cx));
    let (Said::Figure(f), CellLook::Ramp { t }) = (&cf.said, look) else { return None };
    let format = &frame.model.spec.0.scale.format;
    let shared = frame.form.filter(|_| compact && !(frame.geo.narrow_figures && *format == widget_core::Format::Integer)).zip(f.value().measured().filter(|_| !matches!(f.value(), widget_core::Value::Partial { bound: widget_core::Bound::AtLeast, .. }))).and_then(|(form, n)| widget_core::format::format_shared(n, format, &form).ok());
    let text = shared.unwrap_or_else(|| cell_figure(f.value(), format, compact, frame.geo.narrow_figures, cx));
    let font_for = |text: &str| {
        let tall = (rect.height() >= st.cell_font_min_height).then_some(st.cell_font);
        tall.into_iter().chain([st.cell_compact_font]).find(|&font| cx.text.width(text, &cx.ty(font)) <= max_w)
    };
    let (font, text) = match font_for(&text) {
        Some(font) => (font, text),
        None if *format == widget_core::Format::Integer && !matches!(f.value(), widget_core::Value::Partial { .. }) => {
            let least = cell_figure(f.value(), format, true, true, cx);
            (font_for(&least)?, least)
        }
        None => return None,
    };
    let fill: Color = cx.tokens.ramp(legend::kind_of(frame.census.span.ramp)).at(t.from).into();
    let ground = cx.ink(scene_style::ColourRole::SurfaceCanvas);
    let shade = widget_core::ctx::mix(ground, fill, cell_opacity(frame.census.span.ramp, cx));
    let ink = readable_on(shade, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark));
    let shaped = cx.shape(&text, font, None);
    let tx = (rect.x0 + f32::midpoint(rect.width(), -shaped.width)).round();
    Some(((tx, shaped, ink), text))
}

struct Frame<'a> {
    model: &'a MatrixModel,
    next: Option<&'a MatrixModel>,
    geo: &'a Geo,
    slots: &'a [(usize, f32)],
    col_names: &'a [String],
    census: &'a Census,
    next_census: Option<&'a Census>,
    compact: &'a [bool],
    form: Option<widget_core::format::Shared>,
    series: &'a Dealt<Arc<str>>,
}

fn place_row(f: &Frame<'_>, i: usize, y: f32, cx: &Ctx<'_>) -> PlacedRow {
    let st = &cx.styles.heat_matrix;
    let (m, g) = (f.model, f.geo);
    let key = m.rows.rows()[i].key.clone();
    let half = f32::midpoint(st.cell_gap, 0.0);
    let mut rf = facts::row(m, i);
    let mut x = g.grid.x0 - g.gutter;
    let art = rf.head.art.filter(|_| g.flags).map(|a| {
        let h = st.flag_h.min(g.ch - st.cell_gap - st.cell_gap).max(0.0);
        let w = if st.flag_h > 0.0 { st.flag_w * h / st.flag_h } else { 0.0 };
        let r = Rect::from_size(x, (y + f32::midpoint(g.ch, -h)).round(), w, h);
        x += st.flag_w + st.flag_gap;
        (r, a.clone())
    });
    rf.art = art.as_ref().and_then(|(_, a)| unshown(a, cx));
    let name_look = rf.head.name.look;
    let ink = if name_look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let room = fits(g.grid.x0 - st.pad - x);
    let shaped = if art.as_ref().is_some_and(|(_, a)| a.is_flag()) { cx.fit_name(&rf.head.name.drawn, st.name_font, room, true, g.names) } else { cx.fit_label(&rf.head.name.drawn, st.name_font, room) };
    let name = Some((x, shaped, ink));
    let next_row = f.next.and_then(|n| n.rows.position(&key).map(|j| (n, j)));
    let mut cells = Vec::with_capacity(f.slots.len());
    for (k, &(c, x)) in f.slots.iter().enumerate() {
        let column = m.columns.rows()[c].key.0.clone();
        let cf = facts::cell(m, i, &column);
        let nf = next_row.filter(|(n, _)| n.columns.position(&RowKey(column.clone())).is_some()).map(|(n, j)| facts::cell(n, j, &column));
        let (look, shown) = look_of(&cf, &m.spec.0.hidden, f.census, nf.as_ref().zip(f.next_census), f.series, cx);
        let rect = Rect::new(x + half, y + half, x + g.cw - half, y + g.ch - half);
        let (label, said) = cell_label(&cf, &look, rect, f, f.compact.get(k).copied().unwrap_or(true), cx).map_or((None, None), |(label, said)| (Some(label), Some(said)));
        let col_name = &f.col_names[k];
        let drills = m.spec.0.drill.is_some() && !cf.parts.is_empty();
        let partial = !cf.own && matches!(&cf.said, Said::Figure(f) if matches!(f.value(), Value::Partial { .. }));
        cells.push(PlacedCell { column, rect, look, label, drills, partial, shown, name: format!("{} \u{2192} {col_name}", rf.head.name.drawn), printed: cf.printed(), spoken: cf.spoken(), said });
    }
    let margin = g.margin.map(|r| {
        let shown = rf.margin_shown().unwrap_or(Shown::Exact);
        let text = margin_text(m, i, g.margin_compact, cx).map(|s| {
            let t = cx.fit_whole(&s, st.margin_font, fits(r.width() - g.rest - st.margin_gap));
            (r.x0 + g.rest + st.margin_gap, t)
        });
        let rest = rest_text(m, i, g.margin_compact, cx).filter(|_| g.rest > 0.0).map(|(s, _)| {
            let t = cx.fit_whole(&s, st.margin_font, fits(g.rest - st.margin_gap));
            (r.x0 + st.margin_gap, t)
        });
        PlacedMargin { text, rest, shown }
    });
    let printed = rf.margin_printed().unwrap_or_default();
    let spoken = (rf.head.name.spoken.clone(), printed, rf.speech());
    PlacedRow { index: i, key, y, held: false, art, name, name_shown: Shown::of(name_look), art_unshown: rf.art, cells, margin, spoken, stamp: Stamp::fresh() }
}

fn place_columns(model: &MatrixModel, geo: &Geo, slots: &[(usize, f32)], cx: &Ctx<'_>) -> Vec<PlacedColumn> {
    let st = &cx.styles.heat_matrix;
    let mut out = Vec::new();
    for &(c, x) in slots {
        let h = facts::column_head(model, c);
        let art = h.art.zip(geo.column_flag).map(|(a, (w, fh))| (Rect::from_size((x + f32::midpoint(geo.cw, -w)).round(), (geo.grid.y0 - st.head_gap - fh).max(geo.top).round(), w, fh), a.clone()));
        let code = (art.is_none() && geo.cw >= st.flag_min_width).then(|| {
            let t = cx.fit_whole(h.short.unwrap_or(&h.name.drawn), st.head_font, fits(geo.cw - st.cell_gap));
            let ink = if h.name.look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
            ((x + f32::midpoint(geo.cw, -t.width)).round(), t, ink)
        });
        out.push(PlacedColumn { key: h.key.0.clone(), x, art, code, name: h.name.spoken });
    }
    out
}

pub fn reordered(model: &MatrixModel, order: &[RowKey]) -> Option<MatrixModel> {
    let now: Vec<&RowKey> = model.rows.rows().iter().map(|r| &r.key).collect();
    if order.len() != now.len() || order.iter().zip(&now).all(|(a, b)| a == *b) || !order.iter().all(|k| model.rows.position(k).is_some()) {
        return None;
    }
    let mut rows = Table::new(model.rows.columns().to_vec());
    for k in order {
        let r = model.rows.row(k)?;
        rows.push(r.key.clone(), r.cells.clone()).ok()?;
    }
    let mut columns = Table::new(model.columns.columns().to_vec());
    let placed: Vec<&RowKey> = order.iter().filter(|k| model.columns.position(k).is_some()).collect();
    let rest = model.columns.rows().iter().map(|r| &r.key).filter(|k| !order.contains(k));
    for k in placed.into_iter().chain(rest) {
        let r = model.columns.row(k)?;
        columns.push(r.key.clone(), r.cells.clone()).ok()?;
    }
    Some(MatrixModel { hour: model.hour, spec: model.spec.clone(), columns, rows })
}

#[derive(PartialEq)]
enum Tie {
    Shown(String),
    Exact(widget_core::Fixed),
}

pub(crate) fn held_ties(model: &MatrixModel, before: &[RowKey], compact: bool, cx: &Ctx<'_>) -> Option<MatrixModel> {
    let at = model.rows.column(col::TIE)?;
    let value = |i: usize, name: &str| model.rows.column(name).and_then(|c| model.rows.get(i, c)).and_then(|c| c.base().value());
    let tie = |i: usize| {
        let score = model.rows.get(i, at).and_then(|c| c.base().value())?;
        let exact = score.measured()?;
        match value(i, col::MARGIN) == Some(score) {
            true => margin_text(model, i, compact, cx).map(Tie::Shown),
            false => Some(Tie::Exact(exact)),
        }
    };
    let was = |k: &RowKey| before.iter().position(|b| b == k).unwrap_or(usize::MAX);
    let ties: Vec<Option<Tie>> = (0..model.rows.len()).map(tie).collect();
    let mut order: Vec<usize> = (0..model.rows.len()).collect();
    let mut start = 0;
    while start < order.len() {
        let group = &ties[start];
        let mut end = start + 1;
        while group.is_some() && end < order.len() && ties[end] == *group {
            end += 1;
        }
        order[start..end].sort_by_key(|&i| (was(&model.rows.rows()[i].key), i));
        start = end;
    }
    let keys: Vec<RowKey> = order.into_iter().map(|i| model.rows.rows()[i].key.clone()).collect();
    reordered(model, &keys)
}

fn dragged_order(model: &MatrixModel, state: &MatrixState, geo: &Geo) -> Option<Vec<RowKey>> {
    let d = state.drag.as_ref().filter(|d| d.drag.moved)?;
    let mut order: Vec<RowKey> = model.rows.rows().iter().map(|r| r.key.clone()).collect();
    let from = order.iter().position(|k| *k == d.drag.key)?;
    let key = order.remove(from);
    let (lead, pitch, scroll, at) = if d.across { (geo.grid.x0, geo.cw, state.scroll_x, d.drag.at.x) } else { (geo.grid.y0, geo.ch, state.list.scroll.at(), d.drag.at.y) };
    let to = (((at - d.drag.grab - lead + scroll) / pitch.max(1.0)).round().max(0.0) as usize).min(order.len());
    order.insert(to, key);
    Some(order)
}

pub(crate) fn pair_name(model: &MatrixModel, row: &RowKey, column: &str) -> String {
    let name = |n: Option<String>, key: &str| n.unwrap_or_else(|| key.split_once('#').map_or(key, |(t, _)| t).to_owned());
    let from = name(model.rows.position(row).map(|i| facts::row_head(model, i).name.drawn), row.as_str());
    let to = name(model.columns.position(&RowKey::from(column)).map(|c| facts::column_head(model, c).name.drawn), column);
    format!("{from} \u{2192} {to}")
}

pub(crate) fn drilled_model(model: &MatrixModel, state: &MatrixState) -> Option<Valid<BreakdownModel>> {
    let (row, column) = state.drill.as_ref()?;
    let drill = model.spec.0.drill.as_ref()?;
    let i = model.rows.position(row);
    let pair = pair_name(model, row, column);
    let (value, parts): (Value, &[Part]) = match i {
        Some(i) => match facts::cell(model, i, column).said {
            Said::Figure(f) => (f.value().clone(), facts::parts_of(model, i, column)),
            _ => (Value::Zero, &[]),
        },
        None => (Value::Zero, &[]),
    };
    let mut b = BreakdownBuilder::new(model.hour, Form::Parts, &drill.noun, model.spec.0.scale.format.clone());
    b.title(&drill.title).whole(value.clone()).unit(&drill.unit).hierarchy(PAIR).basis(&format!("{}>{column}", row.as_str()));
    b.empty_state(widget_core::body::nothing(facts::NONE_BETWEEN, [&value]));
    b.part(PAIR, Who::unpainted(TextValue::from_option(Some(&pair), widget_core::value::Reason::new(crate::matrix::model::NO_NAME).expect("a fixed reason"))), value).title(&format!("{pair} {}", drill.noun)).rest();
    let mut sorted: Vec<&Part> = parts.iter().collect();
    sorted.sort_by(|a, b| b.value.measured().cmp(&a.value.measured()).then_with(|| a.key.cmp(&b.key)));
    for p in sorted {
        b.child(PAIR, &p.key, Who::unpainted(p.name.clone()), p.value.clone());
    }
    b.build().ok()
}

pub(crate) fn parts_state(state: &MatrixState) -> BreakdownState {
    let mut s = state.parts.clone();
    s.every = state.expanded;
    let step = Step::Row(RowKey::from(PAIR));
    if s.path.first() != Some(&step) {
        s.path = vec![step];
    }
    s.root = usize::from(state.root);
    s
}

#[derive(Clone, PartialEq)]
struct Context {
    geo: Geo,
    slots: Vec<(usize, f32)>,
    compact: Vec<bool>,
    form: Option<widget_core::format::Shared>,
}

fn cell_form(m: &MatrixModel, rows: (usize, usize), slots: &[(usize, f32)]) -> Option<widget_core::format::Shared> {
    let values: Vec<widget_core::Fixed> = (rows.0..rows.1.min(m.rows.len()))
        .flat_map(|i| {
            slots.iter().filter_map(move |&(c, _)| {
                let cf = facts::cell(m, i, &m.columns.rows()[c].key.0);
                match &cf.said {
                    Said::Figure(f) if !cf.own && !cf.empty => f.value().measured(),
                    _ => None,
                }
            })
        })
        .collect();
    widget_core::format::set_forms(&values, &m.spec.0.scale.format).into_iter().find(widget_core::format::Shared::compacted)
}

fn drilled(model: &MatrixModel, state: &MatrixState, body: Rect, cx: &Ctx<'_>, previous: Option<&mut Previous<'_, HeatMatrix>>) -> Option<Box<Drilled>> {
    let m = drilled_model(model, state)?;
    let s = parts_state(state);
    let prior = previous.and_then(|p| {
        let d = p.layout.drilled.take()?;
        Some((d, parts_state(p.state), p.body))
    });
    let layout = match prior {
        Some((d, ps, pb)) => <Breakdown as Family>::layout(&m, None, &s, body, cx, Some(Previous { model: &d.model, next: None, state: &ps, body: pb, layout: d.layout })),
        None => <Breakdown as Family>::layout(&m, None, &s, body, cx, None),
    };
    Some(Box::new(Drilled { model: m, layout }))
}

fn active_targets(model: &MatrixModel) -> Option<MatrixModel> {
    let absent = model.rows.column(col::ABSENT)?;
    let mut targets = widget_core::hash::HashSet::default();
    for row in model.rows.rows() {
        if !matches!(row.cells[absent].entry(), Some(crate::matrix::model::Entry::Value(Value::Zero | Value::NotApplicable(_)))) {
            return None;
        }
        for cell in &row.cells {
            targets.extend(cell.entries().iter().map(|(key, _)| key.as_ref()));
            targets.extend(cell.facts().iter().map(|(key, _)| key.as_ref()));
            targets.extend(cell.parts().iter().map(|(key, _)| key.as_ref()));
        }
    }
    if targets.is_empty() || targets.len() >= model.columns.len() {
        return None;
    }
    let mut columns = Table::new(model.columns.columns().to_vec());
    for row in model.columns.rows().iter().filter(|r| targets.contains(r.key.as_str())) {
        columns.push(row.key.clone(), row.cells.clone()).ok()?;
    }
    Some(MatrixModel { columns, ..model.clone() })
}

pub fn layout(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, HeatMatrix>>) -> MatrixLayout {
    let st = &cx.styles.heat_matrix;
    let mut previous = match previous {
        Some(p) if p.model == model && p.next == next && p.state == state && p.body == body => return p.layout,
        other => other,
    };
    let was_drilled = previous.as_ref().and_then(|p| p.layout.drilled.as_ref().and_then(|d| crate::breakdown::bar_rect(&d.layout)).zip(p.state.drill.clone()));
    let was_cell = previous.as_ref().and_then(|p| match &p.layout.drilled {
        None => state.drill.as_ref().and_then(|(r, c)| p.layout.cell_rect(p.model, r, c)),
        Some(_) => p.layout.grow,
    });
    let was_drilled = was_drilled.or_else(|| previous.as_ref().filter(|p| p.layout.drilled.is_none()).and_then(|p| p.layout.shrink.clone()).map(|(r, c, bar)| (bar, (r, c))));
    let drill = drilled(model, state, body, cx, previous.as_mut());
    let seen_rows: Option<widget_core::hash::HashSet<RowKey>> = previous.as_ref().filter(|p| !p.layout.order.is_empty()).map(|p| p.layout.order.iter().cloned().collect());
    let seen_columns: Option<widget_core::hash::HashSet<Arc<str>>> = previous.as_ref().filter(|p| !p.layout.order.is_empty()).map(|p| p.layout.model(p.model).columns.rows().iter().map(|r| r.key.0.clone()).collect());
    let held_order = state.order.as_ref().and_then(|o| reordered(model, o)).or_else(|| previous.as_ref().filter(|_| !state.dragging()).and_then(|p| held_ties(model, &p.layout.order, p.layout.geo.margin_compact, cx)));
    let sparse = (body.width() < cx.styles.frame.compact_width && model.spec.0.axes.is_some() && model.spec.0.margin.is_none())
        .then(|| active_targets(held_order.as_ref().unwrap_or(model))).flatten();
    let shown = sparse.or(held_order).map(Arc::new);
    let base = shown.as_deref().unwrap_or(model);
    let fresh = |m: &MatrixModel| (Sums::of(m, cx), false);
    let reuse = shown.is_none() && !state.dragging() && previous.as_ref().is_some_and(|p| p.layout.shown.is_none() && same_keys(&p.model.columns, &model.columns));
    let was_squared = previous.as_ref().is_some_and(|p| p.layout.squared.is_some());
    let kept = previous.as_mut().map(|p| std::mem::take(&mut p.layout.sums));
    let (prior_squared, kept) = if was_squared { (kept, None) } else { (None, kept) };
    let (sums, held) = match (kept, previous.as_ref()) {
        (Some(s), Some(p)) if reuse => s.moved(p.model, base, cx).unwrap_or_else(|| fresh(base)),
        _ => fresh(base),
    };
    let next_sums = next.map(|n| Sums::of(n, cx));
    let census = sums.tally.census(&base.spec.0.scale);
    let next_census = next.zip(next_sums.as_ref()).map(|(n, s)| s.tally.census(&n.spec.0.scale));
    let series = legend::categories(&base.spec.0.categories, cx.tokens);
    let legend = Legend { open: state.legend_open, ..legend_of(base, &census, &series, cx) };
    let (geo, legend_marks) = geometry(base, body, &legend, &sums, state.expanded, cx);
    let (shown, sums, held, census, legend, geo, legend_marks, squared) = match squared_fit(base, &census, &geo, state, body, cx) {
        Some(fit) => {
            let n = u32::try_from(fit.model.rows.len()).ok();
            let prior_shown = previous.as_ref().and_then(|p| p.layout.shown.as_deref()).filter(|pm| same_keys(&pm.columns, &fit.model.columns));
            let same = prior_squared.zip(prior_shown).and_then(|(s, pm)| s.moved(pm, &fit.model, cx)).is_some_and(|(_, same)| same);
            (Some(Arc::new(fit.model)), fit.sums, same, fit.census, fit.legend, fit.geo, fit.placed, n)
        }
        None => (shown, sums, held, census, legend, geo, legend_marks, None),
    };
    let reuse = reuse && squared.is_none();
    let squared_reuse = squared.is_some() && was_squared && !state.dragging();
    let base = shown.as_deref().unwrap_or(model);
    let shown = match dragged_order(base, state, &geo).and_then(|o| reordered(base, &o)) {
        Some(m) => Some(Arc::new(m)),
        None => shown,
    };
    let m = shown.as_deref().unwrap_or(model);
    let viewport = (geo.grid.width(), geo.grid.height());
    let scroll_x = clamp(state.scroll_x, 0.0, fits(geo.extent_x - viewport.0));
    let (scroll_y, whole) = {
        let track = widget_core::list::pitch(geo.ch, geo.extent_y, viewport.1);
        let scroll = track.clamp(state.list.scroll.at());
        (scroll, track.window(scroll))
    };
    let window = |scroll: f32, view: f32, size: f32, n: usize| {
        if size <= 0.0 || n == 0 {
            return (0, 0);
        }
        let first = ((scroll / size).floor() as usize).min(n);
        let end = (((scroll + view) / size).ceil() as usize).clamp(first, n);
        (first, end)
    };
    let cols = window(scroll_x, viewport.0, geo.cw, m.columns.len());
    let rows_window = window(scroll_y, whole, geo.ch, m.rows.len());
    let followed = m.spec.0.followed.as_ref();
    let focused = state.list.focus.as_ref().filter(|_| state.list.keyboard);
    let slots_of = |(first, end): (usize, usize), at: Option<usize>, focused: Option<usize>, pitch: f32, (scroll, view): (f32, f32)| -> Vec<(usize, f32, bool)> {
        let kept = at.and_then(|f| widget_core::list::kept_in_sight(f, pitch, first..end, |i| (i as f32 * pitch, pitch), (scroll, view)).filter(|&(at, _)| Some(at) != focused).map(|(at, top)| (at, f, top)));
        (first..end).map(|i| kept.filter(|&(at, ..)| at == i).map_or((i, i as f32 * pitch, false), |(_, f, top)| (f, top, true))).collect()
    };
    let focused_column = focused.and_then(|t| match t {
        MatrixTarget::Cell(_, c) | MatrixTarget::Column(c) => m.columns.position(&RowKey(c.clone())),
        _ => None,
    });
    let slots: Vec<(usize, f32)> = slots_of(cols, followed.and_then(|k| m.columns.position(k)), focused_column, geo.cw, (scroll_x, viewport.0)).into_iter().map(|(c, x, _)| (c, x)).collect();
    let row_slots = slots_of(rows_window, followed.and_then(|k| m.rows.position(k)), focused.and_then(MatrixTarget::row).and_then(|k| m.rows.position(k)), geo.ch, (scroll_y, whole));
    let columns = place_columns(m, &geo, &slots, cx);
    let margin_head = geo.margin.zip(m.spec.0.margin.as_ref()).map(|(r, mg)| {
        let t = cx.fit_whole(&mg.header, st.head_font, fits(r.width() - geo.rest - st.margin_gap));
        (r.x0 + geo.rest + st.margin_gap, t)
    });
    let rest_head = geo.margin.zip(m.spec.0.margin.as_ref().and_then(|mg| mg.rest.as_deref())).filter(|_| geo.rest > 0.0).map(|(r, rest)| {
        let t = cx.fit_whole(rest, st.head_font, fits(geo.rest - st.margin_gap));
        (r.x0 + st.margin_gap, t)
    });
    let axes = axis_words(m, &geo, cx);
    let shortened = !slots.iter().all(|&(c, _)| full_fits(m, rows_window, &m.columns.rows()[c].key.0, geo.cw, cx));
    let compact: Vec<bool> = vec![shortened; slots.len()];
    let form = cell_form(m, rows_window, &slots);
    let ctx = Context { geo, slots: slots.clone(), compact: compact.clone(), form };
    let mut old: HashMap<RowKey, PlacedRow> = HashMap::default();
    let mut stamps = (Stamp::fresh(), Stamp::fresh(), Stamp::fresh());
    let mut keep_ctx = false;
    let mut prev_model = None;
    let mut prev_next = None;
    let mut prev_shown: Option<Arc<MatrixModel>> = None;
    if let Some(p) = previous.filter(|_| reuse || squared_reuse) {
        let pl = p.layout;
        if squared_reuse {
            prev_shown.clone_from(&pl.shown);
        }
        let same_ctx = Context { geo: pl.geo, slots: pl.columns.iter().filter_map(|c| m.columns.position(&RowKey(c.key.clone())).map(|at| (at, c.x))).collect(), compact: pl.compact.clone(), form: pl.form } == ctx && pl.census.span == census.span && pl.next_census.as_ref().map(|c| &c.span) == next_census.as_ref().map(|c| &c.span);
        keep_ctx = same_ctx && p.model.spec == model.spec && pl.columns == columns;
        if keep_ctx && pl.legend == legend && pl.margin_head == margin_head && pl.rest_head == rest_head && pl.axes == axes && pl.legend_marks == legend_marks {
            stamps.0 = pl.chrome;
            stamps.1 = pl.heads;
        }
        if held && pl.geo == geo && p.state.draws_as(state) && p.body == body && p.next.is_none() == next.is_none() {
            stamps.2 = pl.overlay;
        }
        old = pl.visible.into_iter().map(|r| (r.key.clone(), r)).collect();
        prev_model = Some(p.model);
        prev_next = p.next;
    }
    let prev_model: Option<&MatrixModel> = if squared_reuse { prev_shown.as_deref() } else { prev_model };
    let col_names: Vec<String> = slots.iter().map(|&(c, _)| facts::column_head(m, c).name.drawn).collect();
    let frame = Frame { model: m, next, geo: &geo, slots: &slots, col_names: &col_names, census: &census, next_census: next_census.as_ref(), compact: &compact, form, series: &series };
    let mut visible = Vec::with_capacity(row_slots.len());
    for &(i, y, held) in &row_slots {
        let key = &m.rows.rows()[i].key;
        if let (true, Some(pm), Some(p)) = (keep_ctx, prev_model, old.remove(key))
            && p.y == y
            && let Some(j) = pm.rows.position(key)
        {
            let next_columns = match (next, prev_next) {
                (Some(n), Some(pn)) => same_keys(&n.columns, &pn.columns),
                (None, None) => true,
                _ => false,
            };
            let next_same = next_columns && unchanged(next.and_then(|n| n.rows.position(key).map(|k| (&n.rows, k))), prev_next.and_then(|n| n.rows.position(key).map(|k| (&n.rows, k))), None);
            let stamp = row_stamp((&m.rows, i), Some(((&pm.rows, j), p.stamp)), None, i == j && next_same);
            if stamp == p.stamp {
                visible.push(PlacedRow { held, ..p });
                continue;
            }
        }
        visible.push(PlacedRow { held, ..place_row(&frame, i, y, cx) });
    }
    let order: Vec<RowKey> = m.rows.rows().iter().map(|r| r.key.clone()).collect();
    let entered_rows = seen_rows.map(|seen| order.iter().filter(|k| !seen.contains(*k)).cloned().collect()).unwrap_or_default();
    let entered_columns = seen_columns.map(|seen| m.columns.rows().iter().map(|r| r.key.0.clone()).filter(|k| !seen.contains(k)).collect()).unwrap_or_default();
    MatrixLayout {
        geo,
        scroll_x,
        scroll_y,
        whole,
        cols,
        compact,
        form,
        rows_window,
        census,
        next_census,
        legend,
        legend_marks,
        margin_head,
        rest_head,
        axes,
        columns,
        visible,
        chrome: stamps.0,
        heads: stamps.1,
        overlay: stamps.2,
        sums,
        next_sums,
        shown,
        order,
        entered_rows,
        entered_columns,
        grow: drill.as_ref().and(was_cell),
        shrink: if drill.is_none() { was_drilled.map(|(bar, (r, c))| (r, c, bar)) } else { None },
        drilled: drill,
        squared,
    }
}

struct Squared {
    model: MatrixModel,
    sums: Sums,
    census: Census,
    legend: Legend,
    geo: Geo,
    placed: legend::Placed,
}

fn whole_in(g: &Geo, slack: f32) -> bool {
    g.extent_x <= g.grid.width() + slack && g.extent_y <= g.grid.height() + slack
}

pub fn squared(m: &MatrixModel, n: usize) -> Option<MatrixModel> {
    if n == 0 || n >= m.rows.len() && n >= m.columns.len() {
        return None;
    }
    let mut keep: Vec<usize> = (0..m.rows.len().min(n)).collect();
    if let Some(f) = m.spec.0.followed.as_ref().and_then(|k| m.rows.position(k)).filter(|&f| f >= n) {
        keep.pop();
        keep.push(f);
    }
    let keys: Vec<&RowKey> = keep.iter().map(|&i| &m.rows.rows()[i].key).collect();
    let shared: Vec<usize> = (0..m.columns.len()).filter(|&c| keys.contains(&&m.columns.rows()[c].key)).collect();
    let picked = if shared.is_empty() { (0..m.columns.len().min(n)).collect() } else { shared };
    let mut columns = Table::new(m.columns.columns().to_vec());
    for &c in &picked {
        let r = &m.columns.rows()[c];
        columns.push(r.key.clone(), r.cells.clone()).ok()?;
    }
    let kept: Vec<&str> = picked.iter().map(|&c| m.columns.rows()[c].key.as_str()).collect();
    let at = m.rows.column(col::CELLS);
    let mut rows = Table::new(m.rows.columns().to_vec());
    for &i in &keep {
        let r = &m.rows.rows()[i];
        let mut cells = r.cells.clone();
        if let Some(MCell::Entries(list)) = at.and_then(|a| cells.get_mut(a)) {
            *list = list.iter().filter(|(k, _)| kept.contains(&&**k)).cloned().collect();
        }
        rows.push(r.key.clone(), cells).ok()?;
    }
    Some(MatrixModel { hour: m.hour, spec: m.spec.clone(), columns, rows })
}

fn squared_fit(base: &MatrixModel, whole: &Census, geo: &Geo, state: &MatrixState, body: Rect, cx: &Ctx<'_>) -> Option<Squared> {
    let whole_in = |g: &Geo| whole_in(g, cx.styles.frame.fit_slack);
    if whole_in(geo) || geo.size == Some(Size::Wide) || state.dragging() || geo.cw <= 0.0 || geo.ch <= 0.0 {
        return None;
    }
    let least = cx.styles.heat_matrix.square_least_count as usize;
    let mut head_cache: HashMap<RowKey, HeadMeasure> = HashMap::default();
    let mut margin_cache: HashMap<String, u32> = HashMap::default();
    let mut fit = |n: usize| -> Option<Squared> {
        let model = squared(base, n)?;
        let sums = Sums::of_squared(&model, cx, &mut head_cache, &mut margin_cache);
        let census = Census { span: whole.span.clone(), ..sums.tally.census(&model.spec.0.scale) };
        let series = legend::categories(&model.spec.0.categories, cx.tokens);
        let legend = Legend { open: state.legend_open, ..legend_of(&model, &census, &series, cx) };
        let (geo, placed) = geometry(&model, body, &legend, &sums, state.expanded, cx);
        Some(Squared { model, sums, census, legend, geo, placed })
    };
    let start = ((geo.grid.height() / geo.ch).floor() as usize).min((geo.grid.width() / geo.cw).floor() as usize).max(least);
    let mut best = fit(start)?;
    if !whole_in(&best.geo) && start > least {
        let mut lo = least;
        let mut hi = start - 1;
        let mut found: Option<Squared> = None;
        while lo <= hi {
            let mid = lo.midpoint(hi);
            let candidate = fit(mid)?;
            if whole_in(&candidate.geo) {
                found = Some(candidate);
                lo = mid + 1;
            } else if mid == least {
                best = candidate;
                break;
            } else {
                hi = mid - 1;
            }
        }
        if let Some(f) = found {
            best = f;
        } else if !whole_in(&best.geo) {
            best = fit(least)?;
        }
    } else if whole_in(&best.geo) {
        let mut n = start;
        while let Some(f) = fit(n + 1).filter(|f| whole_in(&f.geo)) {
            n += 1;
            best = f;
        }
    }
    Some(best)
}

pub(crate) fn ramp_kind(layout: &MatrixLayout) -> RampKind {
    legend::kind_of(layout.census.span.ramp)
}
