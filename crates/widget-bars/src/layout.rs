use std::sync::Arc;

use scene_marks::motion::{Decimal, nice_ceiling, ticks};
use scene_marks::{Color, Corners, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::{BarsStyle, ColourRole, Density, Mode, SpaceRole, TypeRole};
use widget_core::ctx::{Ctx, baseline, mix, readable_on};
use widget_core::fit::{Priority, Slot, allocate, longest_indices, use_alt_for_group_with};
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::{Cell, Paint, RowKey, Table};
use widget_core::paint::{LegendEntry, legend_height, missing_stub, tick_label};
use widget_core::value::Reason;
use widget_core::{Art, Format, Formatted, ListState, Look, Previous, Rows, TextValue, Value};

use crate::facts::{Facts, Part, Said, Shape, compose, text_of, tween_to, tweens};
use widget_core::stamp::{At, row_stamp, unchanged};
use widget_core::{Fact, Share, Shown};
use crate::family::Bars;

use crate::model::{AxisChoice, BarsModel, BarsSpec, Form, col};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BarTarget {
    Row(RowKey),
    Side(RowKey, Side),
    Part(RowKey, Arc<str>),
    Opponent(RowKey, Option<RowKey>),
}

impl BarTarget {
    pub fn row(&self) -> &RowKey {
        match self {
            BarTarget::Row(k) | BarTarget::Side(k, _) | BarTarget::Part(k, _) | BarTarget::Opponent(k, _) => k,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarsState {
    pub list: ListState<BarTarget>,
}

#[derive(Clone, Debug, Default)]
pub struct Cols {
    pub name: Option<usize>,
    pub art: Option<usize>,
    pub paint: Option<usize>,
    pub section: Option<usize>,
    pub action: Option<usize>,
    pub country: Option<usize>,
    pub short: Option<usize>,
    pub rank: Option<usize>,
    pub value: Option<usize>,
    pub target: Option<usize>,
    pub readout: Option<usize>,
    pub note: Option<usize>,
    pub shortfall: Option<usize>,
    pub whole: Option<usize>,
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub opp: Option<usize>,
    pub opp_name: Option<usize>,
    pub opp_art: Option<usize>,
    pub opp_paint: Option<usize>,
    pub opp_value: Option<usize>,
    pub inflow: Option<usize>,
    pub outflow: Option<usize>,
    pub caption: Option<usize>,
    pub parts: Vec<usize>,
    pub head: Vec<usize>,
}

impl Cols {
    pub fn of(t: &Table) -> Self {
        let c = |k: &str| t.column(k);
        Cols {
            name: c(col::NAME),
            art: c(col::ART),
            paint: c(col::PAINT),
            section: c(col::SECTION),
            action: c(col::ACTION),
            country: c(col::COUNTRY),
            short: c(col::SHORT),
            rank: c(col::RANK),
            value: c(col::VALUE),
            target: c(col::TARGET),
            readout: c(col::READOUT),
            note: c(col::READOUT_NOTE),
            shortfall: c(col::SHORTFALL),
            whole: c(col::WHOLE),
            left: c(col::LEFT),
            right: c(col::RIGHT),
            opp: c(col::OPP),
            opp_name: c(col::OPP_NAME),
            opp_art: c(col::OPP_ART),
            opp_paint: c(col::OPP_PAINT),
            opp_value: c(col::OPP_VALUE),
            inflow: c(col::IN),
            outflow: c(col::OUT),
            caption: c(col::CAPTION),
            parts: t.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(col::PART)).map(|(i, _)| i).collect(),
            head: [col::RANK, col::ART, col::NAME, col::SECTION, col::COUNTRY].iter().filter_map(|k| c(k)).collect(),
        }
    }
}

pub fn cell<'a>(t: &'a Table, row: usize, column: Option<usize>) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    column.map_or(&EMPTY, |c| t.cell(row, c))
}

pub fn value_at(t: &Table, row: usize, column: Option<usize>) -> Option<&Value> {
    cell(t, row, column).value()
}

pub fn magnitude(v: Option<&Value>) -> Option<f32> {
    v.and_then(Value::measured).map(|f| f.approx_f64() as f32)
}

pub const NO_CELL: &str = "This reading holds no value for this row.";

pub fn unrecorded() -> Value {
    Value::NotRecorded(Reason::new(NO_CELL).expect("fixed reason"))
}

pub fn formatted(v: &Value, format: &Format) -> Formatted {
    widget_core::fact::printed(v, format)
}

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisPlace {
    pub origin: f32,
    pub sign: f32,
    pub span: f32,
    pub target: f32,
    pub data: Tween<f32>,
}

impl AxisPlace {
    pub fn scale(&self) -> f32 {
        let shown = self.target.max(self.data.from).max(self.data.to);
        if shown > 0.0 { self.span / shown } else { 0.0 }
    }

    pub fn px(&self, x: f32) -> f32 {
        self.origin + self.sign * x * self.scale()
    }

    fn data(&self, px: f32) -> f32 {
        let s = self.scale();
        if s > 0.0 { px / s } else { 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Any,
    Positive,
    Negative,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Band { rect: Rect, role: ColourRole },
    Focus { rect: Rect },
    Bar { axis: usize, rect: Tween<Rect>, colour: Color, corners: Corners, radius: f32, sign: Sign },
    Outline { axis: usize, rect: Tween<Rect>, colour: Color, width: f32, radius: f32, corners: Corners },
    Hatch { axis: Option<usize>, rect: Tween<Rect> },
    Tick { axis: usize, x: Tween<f32>, y0: f32, y1: f32, width: f32, colour: Color },
    Text { axis: Option<usize>, origin: Tween<Point>, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art },
    Rule { rect: Rect, role: ColourRole },
    Shown { field: Field, shown: Shown },
    Own(Option<BarTarget>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Rank,
    Art,
    Value,
    Target,
    Shortfall,
    Whole,
    Part(Arc<str>),
    Share(Arc<str>),
    Composition,
    Left,
    Right,
    Ours,
    Theirs,
    Inflow,
    Outflow,
    Caption,
    Readout,
    OpponentArt,
}

impl Field {
    pub fn name(&self) -> String {
        match self {
            Field::Name => "name".into(),
            Field::Rank => "rank".into(),
            Field::Art => "art".into(),
            Field::Value => "value".into(),
            Field::Target => "target".into(),
            Field::Shortfall => "shortfall".into(),
            Field::Whole => "whole".into(),
            Field::Part(k) => k.to_string(),
            Field::Share(k) => format!("{k} share"),
            Field::Composition => "composition".into(),
            Field::Left => "left".into(),
            Field::Right => "right".into(),
            Field::Ours => "ours".into(),
            Field::Theirs => "theirs".into(),
            Field::Inflow => "in".into(),
            Field::Outflow => "out".into(),
            Field::Caption => "caption".into(),
            Field::Readout => "readout".into(),
            Field::OpponentArt => "opponent art".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub name: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    pub slot: Key,
    pub bar: Key,
    pub head: Key,
    pub group: Key,
}

impl Ids {
    fn of(key: &RowKey) -> Self {
        let rk = key.as_str();
        Ids {
            slot: Key::of(("bars", "row", rk)),
            bar: Key::of(("bars", "bar", rk)),
            head: Key::of(("bars", "head", rk)),
            group: Key::of(("bars", "group", rk)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub index: usize,
    pub key: RowKey,
    pub top: f32,
    pub height: f32,
    pub marks: Vec<Mark>,
    pub labels: Vec<Rect>,
    pub areas: Vec<(BarTarget, Rect)>,
    pub entering: Vec<(Arc<str>, Arc<str>)>,
    pub spoken: Spoken,
    pub section: bool,
    pub axes: u32,
    pub head: usize,
    pub name_missing: bool,
    pub art: Option<Arc<str>>,
    pub opp_art: Option<Arc<str>>,
    pub ids: Ids,
    pub head_stamp: Stamp,
    pub stamp: Stamp,
}

impl PartialEq for Placed {
    fn eq(&self, o: &Self) -> bool {
        (self.index, &self.key, self.top, self.height, self.section, self.axes, self.head, self.name_missing, &self.art, &self.opp_art)
            == (o.index, &o.key, o.top, o.height, o.section, o.axes, o.head, o.name_missing, &o.art, &o.opp_art)
            && self.marks == o.marks
            && self.labels == o.labels
            && self.areas == o.areas
            && self.entering == o.entering
            && self.spoken == o.spoken
            && self.ids == o.ids
    }
}

impl Mark {
    pub fn axis(&self) -> Option<usize> {
        match self {
            Mark::Bar { axis, .. } | Mark::Outline { axis, .. } | Mark::Tick { axis, .. } | Mark::Text { axis: Some(axis), .. } | Mark::Hatch { axis: Some(axis), .. } => Some(*axis),
            _ => None,
        }
    }
}

fn axes_of(marks: &[Mark]) -> u32 {
    marks.iter().filter_map(Mark::axis).fold(0, |used, axis| used | 1 << axis)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Geo {
    pub left: f32,
    pub right: f32,
    pub rank_x: f32,
    pub media_x: f32,
    pub media_w: f32,
    pub name_x: f32,
    pub name_w: f32,
    pub plot_left: f32,
    pub plot_right: f32,
    pub centre: f32,
    pub gutter_left: f32,
    pub gutter_right: f32,
    pub readout_x: f32,
    pub readout_w: f32,
    pub pair_x: f32,
    pub pair_w: f32,
    pub right_plot_left: f32,
    pub right_plot_right: f32,
    pub right_name_x: f32,
    pub right_name_w: f32,
    pub show_readout: bool,
    pub show_pair: bool,
    pub value_inside: bool,
    pub use_tags: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AxisTicks {
    pub top: f32,
    pub height: f32,
    pub ticks: Vec<(Decimal, ShapedText)>,
}

#[derive(Clone, Debug)]
pub struct BarsLayout {
    pub body: Rect,
    pub form: Form,
    pub cols: Cols,
    pub geo: Geo,
    pub row_height: f32,
    pub bar_height: f32,
    pub tops: Vec<(f32, f32)>,
    pub shown: usize,
    pub rows_top: f32,
    pub viewport: f32,
    pub extent: f32,
    pub scroll: f32,
    pub axes: Vec<AxisPlace>,
    pub ticks: Option<AxisTicks>,
    pub caption: Option<Rect>,
    pub warnings: Vec<(Rect, ShapedText)>,
    pub legend: Option<(Rect, Vec<LegendEntry>)>,
    pub visible: Vec<Placed>,
    pub chrome: Stamp,
    spare: Vec<Placed>,
    name_widths: Vec<(TextValue, f32)>,
}

impl BarsLayout {
    pub fn row_rect(&self, i: usize) -> Rect {
        let (top, h) = self.tops.get(i).copied().unwrap_or_default();
        let y = self.rows_top + top - self.scroll;
        Rect::new(self.body.x0, y, self.body.x1, y + h)
    }

    pub fn index_of(&self, model: &BarsModel, key: &RowKey) -> Option<usize> {
        model.rows.position(key).filter(|&i| i < self.shown)
    }

    pub fn placed(&self, key: &RowKey) -> Option<&Placed> {
        self.visible.iter().find(|p| &p.key == key)
    }

    pub fn rows<'a>(&'a self, model: &'a BarsModel) -> RowsOf<'a> {
        RowsOf { model, layout: self }
    }
}

pub struct RowsOf<'a> {
    model: &'a BarsModel,
    layout: &'a BarsLayout,
}

impl Rows<BarTarget> for RowsOf<'_> {
    fn len(&self) -> usize {
        self.layout.shown
    }

    fn target(&self, index: usize) -> BarTarget {
        let (t, c) = (&self.model.rows, &self.layout.cols);
        let key = t.rows()[index].key.clone();
        let left = !matches!(cell(t, index, c.value), Cell::Empty);
        if self.layout.form == Form::Split && !left && !matches!(cell(t, index, c.opp_value), Cell::Empty) {
            BarTarget::Opponent(key, cell(t, index, c.opp).key().cloned())
        } else {
            BarTarget::Row(key)
        }
    }

    fn position(&self, target: &BarTarget) -> Option<usize> {
        let i = self.layout.index_of(self.model, target.row())?;
        let (t, c, form) = (&self.model.rows, &self.layout.cols, self.layout.form);
        let held = |col: Option<usize>| !matches!(cell(t, i, col), Cell::Empty);
        let valid = !is_section(t, c, i)
            && match target {
                BarTarget::Row(_) => form != Form::Split || held(c.value),
                BarTarget::Part(_, part) => {
                    matches!(form, Form::Shares | Form::Stacked)
                        && (c.parts.iter().any(|&p| *t.columns()[p].key == **part) || self.layout.placed(target.row()).is_some_and(|p| p.entering.iter().any(|(k, _)| k == part)))
                }
                BarTarget::Side(..) => form == Form::Paired,
                BarTarget::Opponent(_, opp) => form == Form::Split && held(c.opp_value) && cell(t, i, c.opp).key() == opp.as_ref(),
            };
        valid.then_some(i)
    }

    fn is_heading(&self, index: usize) -> bool {
        is_section(&self.model.rows, &self.layout.cols, index)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.tops.get(index).copied().unwrap_or_default()
    }

    fn name(&self, index: usize) -> &str {
        cell(&self.model.rows, index, self.layout.cols.name).text().and_then(TextValue::text).map_or("", |t| t.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.extent
    }
}

fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}

fn is_section(t: &Table, cols: &Cols, row: usize) -> bool {
    !matches!(cell(t, row, cols.section), Cell::Empty)
}

pub fn layout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>) -> BarsLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Bars>) -> BarsLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn at<'a>(t: &'a Table, hint: usize, key: &RowKey) -> Option<At<'a, Cell>> {
    match t.rows().get(hint) {
        Some(r) if r.key == *key => Some((t, hint)),
        _ => t.position(key).map(|i| (t, i)),
    }
}

struct Reuse<'a> {
    model: &'a BarsModel,
    next: Option<&'a BarsModel>,
    next_frame: bool,
    rows: Vec<Placed>,
}

enum Taken {
    Whole(Placed),
    Head(Placed),
    Nothing,
}

impl Reuse<'_> {
    fn take(&mut self, t: &Table, cols: &Cols, next: Option<&BarsModel>, i: usize, (top, height): (f32, f32)) -> Taken {
        let key = &t.rows()[i].key;
        let j = match self.rows.last() {
            Some(p) if p.key == *key => self.rows.len() - 1,
            _ => match self.rows.iter().rposition(|p| p.key == *key) {
                Some(j) => j,
                None => return Taken::Nothing,
            },
        };
        let p = &self.rows[j];
        let Some(before) = at(&self.model.rows, p.index, key) else { return Taken::Nothing };
        let now = (t, i);
        let shaped = p.height == height && (p.index + 1 < self.model.rows.len()) == (i + 1 < t.len());
        if row_stamp(now, Some((before, p.head_stamp)), Some(&cols.head), shaped) != p.head_stamp {
            return Taken::Nothing;
        }
        let next_same = unchanged(next.and_then(|n| at(&n.rows, i, key)), self.next.and_then(|n| at(&n.rows, p.index, key)), None);
        let whole = row_stamp(now, Some((before, p.stamp)), None, self.next_frame && next_same) == p.stamp;
        let mut p = if j + 1 == self.rows.len() { self.rows.pop().expect("reused row") } else { self.rows.remove(j) };
        if !whole {
            return Taken::Head(p);
        }
        p.index = i;
        p.top = top;
        Taken::Whole(p)
    }
}

struct Prior<'a> {
    rows: Reuse<'a>,
    cols: Cols,
    geo: Geo,
    axes: Vec<AxisPlace>,
    ticks: Option<AxisTicks>,
    caption: Option<Rect>,
    legend: Option<(Rect, Vec<LegendEntry>)>,
    chrome: Stamp,
    row_height: f32,
    bar_height: f32,
    rows_top: f32,
    viewport: f32,
    shown: usize,
    name_widths: Vec<(TextValue, f32)>,
}

fn same_geometry_inputs(pm: &Table, t: &Table, cols: &Cols, shown: usize) -> bool {
    let picks = [cols.name, cols.country, cols.art, cols.opp_art, cols.readout, cols.note, cols.shortfall, cols.inflow, cols.left, cols.right];
    let same = |a: Option<&Cell>, b: Option<&Cell>| match (a, b) {
        (Some(a), Some(b)) => a.same_storage(b),
        (None, None) => true,
        _ => false,
    };
    pm.len() >= shown
        && t.rows()[..shown].iter().zip(pm.rows()).all(|(a, b)| {
            std::sync::Arc::ptr_eq(&a.key.0, &b.key.0) && picks.iter().flatten().all(|&c| same(a.cells.get(c), b.cells.get(c)))
        })
}

fn scale_of(a: &AxisPlace) -> (f32, f32, f32, f32) {
    (a.origin, a.sign, a.target, a.scale())
}

fn layout_from(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Bars>>) -> BarsLayout {
    let next = tween_to(model, next);
    let frame = |n: Option<&BarsModel>| n.map(|n| (n.spec.clone(), n.rows.columns().to_vec()));
    let (mut tops, mut visible, mut prior) = match previous {
        Some(Previous { model: pm, next: pn, state: ps, body: pb, layout: pl }) => {
            let BarsLayout { mut tops, visible: mut old, spare: mut fresh, geo, axes, ticks, caption, legend, chrome, row_height, bar_height, cols, rows_top, viewport, shown, name_widths, .. } = pl;
            tops.clear();
            fresh.clear();
            old.reverse();
            let same = pb == body && ps == state && pm.spec == model.spec && pm.rows.columns() == model.rows.columns();
            let prior = same.then_some(Prior {
                rows: Reuse { model: pm, next: tween_to(pm, pn), next_frame: frame(next) == frame(tween_to(pm, pn)), rows: old },
                cols,
                geo,
                axes,
                ticks,
                caption,
                legend,
                chrome,
                row_height,
                bar_height,
                rows_top,
                viewport,
                shown,
                name_widths,
            });
            (tops, fresh, prior)
        }
        None => (Vec::new(), Vec::new(), None),
    };
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let cols = match &mut prior {
        Some(p) => std::mem::take(&mut p.cols),
        None => Cols::of(t),
    };
    let form = spec.form;
    let pad2 = st.pad_x + st.pad_x;
    let w = body.width() + pad2;
    let h = body.height();

    let shown = match spec.top {
        Some(top) => {
            let (mut data, mut n) = (0usize, 0usize);
            for i in 0..t.len() {
                if !is_section(t, &cols, i) {
                    data += 1;
                    if data > top as usize {
                        break;
                    }
                    n = i + 1;
                }
            }
            n
        }
        None => t.len(),
    };
    let data_count = (0..shown).filter(|&i| !is_section(t, &cols, i)).count();

    let has_caption = spec.caption.is_some() || spec.unranked.is_some() || (form == Form::Paired && (spec.left_header.is_some() || spec.right_header.is_some())) || form == Form::StackedPair;
    let caption_h = if has_caption { st.caption_height } else { 0.0 };
    let legend_entries: Vec<LegendEntry> = if matches!(form, Form::Shares | Form::Stacked) {
        cols.parts
            .iter()
            .map(|&c| {
                let column = &t.columns()[c];
                let hatched = &*column.label == widget_core::format::NOT_RECORDED_LABEL || column.label.ends_with("not recorded");
                LegendEntry { label: column.label.to_string(), colour: column.paint.map_or(Color::TRANSPARENT, |p| p.resolve(cx.tokens)), hatched }
            })
            .collect()
    } else {
        Vec::new()
    };
    let legend_h = if legend_entries.is_empty() && spec.unit.is_none() || !matches!(form, Form::Shares | Form::Stacked) {
        0.0
    } else {
        legend_height(&legend_entries, body.width(), h, spec.unit.as_deref(), cx)
    };
    let want_axis = match spec.axis {
        AxisChoice::On => true,
        AxisChoice::Off => false,
        AxisChoice::Auto => form == Form::Race,
    } && h >= st.axis_min_height
        && w >= st.axis_min_width;
    let axis_h = if want_axis { st.axis_height } else { 0.0 };
    let warning_rects = widget_core::states::warning_rects(spec.warnings.len(), body, body.y0 + st.pad_top, cx);
    let caption_top = warning_rects.last().map_or(body.y0 + st.pad_top, |r| r.y1);
    let rows_top = caption_top + caption_h;
    let rows_bottom = (body.y1 - st.pad_bottom - axis_h - legend_h).max(rows_top + 1.0);
    let viewport = rows_bottom - rows_top;

    let density = |count: usize| {
        let fits = |d: Density| count as f32 * st.row_height.get(d) <= viewport;
        if count > 0 && count <= st.comfortable_max_count as usize && fits(Density::Comfortable) {
            Density::Comfortable
        } else if count > 0 && fits(Density::Normal) {
            Density::Normal
        } else {
            Density::Compact
        }
    };
    let (row_h, bar_h) = match form {
        Form::Net => (if w < st.net_narrow_below { st.net_row_height_narrow } else { st.net_row_height }, st.net_bar_height),
        Form::Shares => (st.share_row_height, st.share_bar_height),
        Form::Stacked => (st.stacked_row_height, st.stacked_bar_height),
        Form::StackedPair => (st.stacked_pair_row_height, st.stacked_pair_bar_height),
        Form::Race | Form::Paired | Form::Split => {
            let d = density(data_count);
            (st.row_height.get(d), st.bar_height.get(d))
        }
    };

    tops.reserve(shown);
    let mut y = 0.0;
    for i in 0..shown {
        let rh = if is_section(t, &cols, i) { st.section_height } else { row_h };
        tops.push((y, rh));
        y += rh;
    }
    let extent = y;

    let mut name_widths = prior.as_mut().map(|p| std::mem::take(&mut p.name_widths)).unwrap_or_default();
    let geo = match &mut prior {
        Some(p) if p.shown == shown && same_geometry_inputs(&p.rows.model.rows, t, &cols, shown) => p.geo.clone(),
        _ => {
            let any = |c: Option<usize>| c.is_some_and(|c| (0..shown).any(|i| !matches!(t.cell(i, c), Cell::Empty)));
            let has_media = any(cols.art) || any(cols.opp_art);
            geometry(model, &cols, shown, body, w, has_media, cx, &mut name_widths)
        }
    };

    let next_rows = next.map(|n| (&n.rows, if n.rows.columns() == t.columns() { cols.clone() } else { Cols::of(&n.rows) }, &n.spec.0));
    let next_value = |i: usize, key: &RowKey, pick: fn(&Cols) -> Option<usize>| -> Option<f32> {
        let (nt, nc, _) = next_rows.as_ref()?;
        let j = match nt.rows().get(i) {
            Some(r) if r.key == *key => i,
            _ => nt.position(key)?,
        };
        magnitude(value_at(nt, j, pick(nc)))
    };

    let mut axes = Vec::new();
    let span_max = |pick: fn(&Cols) -> Option<usize>, abs: bool| -> Tween<f32> {
        if pick(&cols).is_none() && next_rows.as_ref().is_none_or(|(_, nc, _)| pick(nc).is_none()) {
            return Tween::new(0.0, 0.0);
        }
        let mut from: f32 = 0.0;
        let mut to: f32 = 0.0;
        for i in 0..shown {
            let now = magnitude(value_at(t, i, pick(&cols)));
            let later = next_value(i, &t.rows()[i].key, pick).or(now);
            let f = |v: Option<f32>| v.map_or(0.0, |v| if abs { v.abs() } else { v.max(0.0) });
            from = from.max(f(now));
            to = to.max(f(later));
        }
        Tween::new(from, to)
    };
    let fixed = spec.scale_max.map(|f| f.approx_f64() as f32).filter(|v| *v > 0.0);
    let whole = matches!(spec.axis_format, Format::Integer) || matches!(&spec.axis_format, Format::Number(n) if n.decimals == 0);
    let tick_count = cx.styles.time_chart.y_tick_count;
    match form {
        Form::Race => {
            let mut data = span_max(|c| c.value, false);
            let target = span_max(|c| c.target, false);
            data = Tween::new(data.from.max(target.from), data.to.max(target.to));
            let hi = fixed.unwrap_or_else(|| if want_axis { nice_ceiling(f64::from(data.from), tick_count, whole) as f32 } else { data.from });
            let hi = if hi > 0.0 { hi } else { 1.0 };
            axes.push(AxisPlace { origin: geo.plot_left, sign: 1.0, span: geo.plot_right - geo.plot_left, target: hi, data: if fixed.is_some() { Tween::from(hi) } else { data } });
        }
        Form::Shares | Form::Stacked => {
            axes.push(AxisPlace { origin: geo.plot_left, sign: 1.0, span: geo.plot_right - geo.plot_left, target: 1.0, data: Tween::from(1.0) });
        }
        Form::Paired => {
            let l = span_max(|c| c.left, false);
            let r = span_max(|c| c.right, false);
            let data = Tween::new(l.from.max(r.from), l.to.max(r.to));
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            let d = if fixed.is_some() { Tween::from(hi) } else { data };
            axes.push(AxisPlace { origin: geo.centre, sign: -1.0, span: geo.centre - geo.plot_left - geo.gutter_left, target: hi, data: d });
            axes.push(AxisPlace { origin: geo.centre, sign: 1.0, span: geo.plot_right - geo.centre - geo.gutter_right, target: hi, data: d });
        }
        Form::StackedPair => {
            let l = span_max(|c| c.left, false);
            let r = span_max(|c| c.right, false);
            let data = Tween::new(l.from.max(r.from), l.to.max(r.to));
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            axes.push(AxisPlace { origin: geo.plot_left, sign: 1.0, span: geo.plot_right - geo.plot_left, target: hi, data: if fixed.is_some() { Tween::from(hi) } else { data } });
        }
        Form::Split => {
            let l = span_max(|c| c.value, false);
            let r = span_max(|c| c.opp_value, false);
            let data = Tween::new(l.from.max(r.from), l.to.max(r.to));
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            let d = if fixed.is_some() { Tween::from(hi) } else { data };
            axes.push(AxisPlace { origin: geo.plot_right, sign: -1.0, span: geo.plot_right - geo.plot_left, target: hi, data: d });
            axes.push(AxisPlace { origin: geo.right_plot_left, sign: 1.0, span: geo.right_plot_right - geo.right_plot_left, target: hi, data: d });
        }
        Form::Net => {
            let data = span_max(|c| c.value, true);
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            let span = f32::midpoint(geo.plot_right - geo.plot_left, 0.0);
            axes.push(AxisPlace { origin: geo.centre, sign: 1.0, span, target: hi, data: if fixed.is_some() { Tween::from(hi) } else { data } });
        }
    }

    for a in &mut axes {
        a.span = a.span.max(0.0);
    }
    let mut ticks_kept = false;
    let ticks = (want_axis && form == Form::Race).then(|| {
        let a = axes[0];
        let earlier = prior.as_mut().and_then(|p| {
            let same = p.axes.first().is_some_and(|b| b.target == a.target);
            p.ticks.take_if(|t| same && t.top == rows_bottom && t.height == axis_h)
        });
        ticks_kept = earlier.is_some();
        earlier.unwrap_or_else(|| {
            let list = ticks(0.0, f64::from(a.target), tick_count, whole)
                .into_iter()
                .map(|d| (d, cx.shape(&tick_label(d, &spec.axis_format), TypeRole::Label, None)))
                .collect();
            AxisTicks { top: rows_bottom, height: axis_h, ticks: list }
        })
    });
    let caption = has_caption.then(|| Rect::new(geo.left, caption_top, geo.right, rows_top));
    let legend = (legend_h > 0.0).then(|| (Rect::new(geo.left, rows_bottom + axis_h, geo.right, rows_bottom + axis_h + legend_h), legend_entries));
    let chrome = prior
        .as_ref()
        .filter(|p| {
            p.caption == caption
                && p.legend == legend
                && p.geo == geo
                && p.rows_top == rows_top
                && p.viewport == viewport
                && p.axes.len() == axes.len()
                && p.axes.iter().zip(&axes).all(|(a, b)| scale_of(a) == scale_of(b))
                && match (&p.ticks, &ticks) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a == b,
                    (None, Some(_)) => ticks_kept,
                    (Some(_), None) => false,
                }
        })
        .map_or_else(Stamp::fresh, |p| p.chrome);

    let scroll = {
        let max = (extent - viewport).max(0.0);
        state.list.scroll.clamp(0.0, max)
    };
    let placing = |a: &AxisPlace| (a.origin, a.sign, a.scale());
    let same_axes = |p: &Prior<'_>| p.axes.len() == axes.len() && p.axes.iter().zip(&axes).all(|(a, b)| placing(a) == placing(b));
    let mut reuse = prior.and_then(|p| (p.geo == geo && same_axes(&p) && p.row_height == row_h && p.bar_height == bar_h).then_some(p.rows));
    let first = tops.partition_point(|(top, rh)| top + rh <= scroll);
    let mut i = first;
    while i < shown && tops[i].0 < scroll + viewport {
        let taken = reuse.as_mut().map_or(Taken::Nothing, |r| r.take(t, &cols, next, i, tops[i]));
        visible.push(match taken {
            Taken::Whole(p) => p,
            Taken::Head(p) => place(model, &cols, &next_rows, i, tops[i], body, &geo, &axes, bar_h, state, cx, Some(p)),
            Taken::Nothing => place(model, &cols, &next_rows, i, tops[i], body, &geo, &axes, bar_h, state, cx, None),
        });
        i += 1;
    }
    let mut spare = reuse.map(|r| r.rows).unwrap_or_default();
    spare.clear();

    BarsLayout {
        body,
        form,
        cols,
        geo,
        row_height: row_h,
        bar_height: bar_h,
        tops,
        shown,
        rows_top,
        viewport,
        extent,
        scroll,
        axes,
        ticks,
        caption,
        warnings: spec.warnings.iter().zip(warning_rects).map(|(w, r)| (r, widget_core::states::warning_text(w, body, cx))).collect(),
        legend,
        visible,
        chrome,
        spare,
        name_widths,
    }
}

fn readout_width(t: &Table, cols: &Cols, shown: usize, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.bars;
    let style = cx.ty(TypeRole::Data);
    let mut widest: f32 = 0.0;
    for i in 0..shown {
        let text = |c: Option<usize>| cell(t, i, c).text().map(|x| text_of(x).drawn);
        let Some(primary) = text(cols.readout) else { continue };
        let mut wd = cx.text.width(&primary, &style) + st.readout_pad;
        if let Some(n) = text(cols.note) {
            wd += st.readout_part_gap + cx.text.width(&n, &style);
        }
        if let Some(s) = text(cols.shortfall) {
            wd += st.readout_shortfall_gap + cx.text.width(&s, &style);
        }
        widest = widest.max(wd);
    }
    widest
}

fn sample_name_width(
    t: &Table,
    col: Option<usize>,
    shown: usize,
    sample: usize,
    role: TypeRole,
    cx: &Ctx<'_>,
    name_widths: &mut Vec<(TextValue, f32)>,
) -> f32 {
    let Some(c) = col else {
        name_widths.clear();
        return 0.0;
    };
    let name_style = cx.ty(role);
    let mut lengths: Vec<(usize, usize)> = (0..shown)
        .filter_map(|i| t.cell(i, c).text().map(|text| (i, text.text().map_or(usize::MAX, |x| x.as_str().chars().count()))))
        .collect();
    let earlier = std::mem::take(name_widths);
    let mut widest: f32 = 0.0;
    for &(i, _) in longest_indices(&mut lengths, sample) {
        if let Some(text) = t.cell(i, c).text() {
            let width = earlier
                .iter()
                .find(|(prev, _)| prev == text)
                .map_or_else(|| cx.text.width(&name_of(text).drawn, &name_style), |(_, w)| *w);
            name_widths.push((text.clone(), width));
            widest = widest.max(width);
        }
    }
    widest
}

fn sample_value_gutter(t: &Table, col: Option<usize>, shown: usize, sample: usize, cx: &Ctx<'_>) -> f32 {
    let Some(c) = col else { return 0.0 };
    let st = &cx.styles.bars;
    let fmt = &t.columns()[c].format;
    let style = cx.ty(st.value_font);
    let tab = st.partial_tab_gap + cx.styles.table.partial_tab_w;
    let mut lengths: Vec<(usize, usize)> = (0..shown)
        .filter_map(|i| match t.cell(i, c) {
            Cell::Value(v) => Some((i, v.measured().map_or(1, |f| f.approx_f64().abs() as usize))),
            _ => None,
        })
        .collect();
    let mut widest = 0.0f32;
    for &(i, _) in longest_indices(&mut lengths, sample) {
        let Cell::Value(v) = t.cell(i, c) else { continue };
        let f = widget_core::fact::printed(v, fmt);
        let w = if f.look.is_missing() {
            cx.styles.missing.stub_width
        } else {
            cx.text.width(&f.drawn, &style) + if matches!(f.look, Look::Partial | Look::AtLeast) { tab } else { 0.0 }
        };
        widest = widest.max(st.value_gap + w);
    }
    widest
}

fn fit_name_plot(avail: f32, name_min: f32, name_desired: f32, name_max: f32, min_plot: f32) -> f32 {
    let slots = [
        Slot { min: name_min, desired: name_desired.max(name_min), max: name_max, priority: Priority::Primary, grow: false },
        Slot { min: min_plot, desired: min_plot, max: avail.max(0.0), priority: Priority::Secondary, grow: true },
    ];
    allocate(avail, &slots).into_iter().next().unwrap_or(0.0).round()
}

#[expect(clippy::too_many_arguments, reason = "geometry reads every part of the body once and keeps the measured names")]
fn geometry(model: &BarsModel, cols: &Cols, shown: usize, body: Rect, w: f32, media: bool, cx: &Ctx<'_>, name_widths: &mut Vec<(TextValue, f32)>) -> Geo {
    let st: &BarsStyle = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let sample = st.name_sample_count as usize;
    let inset = if body.width() >= st.min_plot + cx.space(SpaceRole::Md) { cx.space(SpaceRole::Xs) } else { 0.0 };
    let left = body.x0 + inset;
    let right = body.x1 - inset;
    let rank_w = if spec.ranks { st.rank_width + st.flag_gap } else { 0.0 };
    let media_w = if media { st.flag_w } else { 0.0 };
    let media_gap = if media { st.flag_gap } else { 0.0 };
    let media_x = left + rank_w;
    let name_x = media_x + media_w + media_gap;
    let any_readout = cols.readout.is_some_and(|c| (0..shown).any(|i| !matches!(t.cell(i, c), Cell::Empty)));
    let mut g = Geo { left, right, rank_x: left, media_x, media_w, name_x, centre: (f32::midpoint(left, right)).round(), ..Geo::default() };
    g.readout_x = right;
    g.right_plot_left = g.centre;
    g.right_plot_right = right;
    g.right_name_x = right;
    let ratio = |r: f32| (r * w).round();
    match spec.form {
        Form::Net => {
            let narrow = w < st.net_narrow_below;
            let pair = cols.inflow.is_some_and(|c| (0..shown).any(|i| !matches!(t.cell(i, c), Cell::Empty)));
            g.show_pair = !narrow && pair;
            g.show_readout = true;
            g.readout_w = if narrow { st.net_readout_narrow } else { st.net_readout };
            g.pair_w = if g.show_pair { st.net_pair } else { 0.0 };
            g.pair_x = right - g.pair_w;
            g.readout_x = g.pair_x - if g.show_pair { st.net_gap } else { 0.0 } - g.readout_w;
            let widest = sample_name_width(t, cols.name, shown, sample, st.name_font, cx, name_widths);
            let avail = (g.readout_x - st.net_gap - name_x - st.name_gap).max(0.0);
            let name_max = st.net_name_max.min(ratio(st.ordered_name_room_ratio).max(st.net_name_narrow));
            let desired = if widest > 0.0 { (widest + st.ordered_name_pad).ceil() } else { ratio(st.net_name_ratio) };
            g.name_w = fit_name_plot(avail, st.net_name_narrow.min(name_max), desired, name_max, st.min_plot);
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = (g.readout_x - st.net_gap).max(g.plot_left + st.min_plot);
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
        Form::Shares => {
            let narrow = w < st.share_narrow_below;
            g.show_readout = !narrow && any_readout;
            g.readout_w = if g.show_readout { st.share_readout } else { 0.0 };
            g.readout_x = right - g.readout_w;
            let plot_end = g.readout_x - if g.show_readout { st.name_gap } else { 0.0 };
            let widest = sample_name_width(t, cols.name, shown, sample, st.name_font, cx, name_widths);
            let avail = (plot_end - name_x - st.name_gap).max(0.0);
            let min = if narrow { st.share_name_narrow } else { st.share_name_min };
            let name_max = st.share_name_max.min(ratio(st.ordered_name_room_ratio).max(min));
            let desired = if widest > 0.0 { (widest + st.ordered_name_pad).ceil() } else { ratio(st.share_name_ratio) };
            g.name_w = fit_name_plot(avail, min.min(name_max), desired, name_max, st.min_plot);
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = plot_end.max(g.plot_left + st.min_plot);
        }
        Form::Stacked => {
            let labels = cols.name.is_some_and(|c| (0..shown).any(|i| !matches!(t.cell(i, c), Cell::Empty)));
            g.show_readout = w >= st.stacked_readout_min_width && any_readout;
            g.readout_w = if g.show_readout { st.stacked_readout } else { 0.0 };
            g.readout_x = right - g.readout_w;
            let plot_end = g.readout_x - if g.show_readout { st.name_gap } else { 0.0 };
            if labels {
                let widest = sample_name_width(t, cols.name, shown, sample, st.name_font, cx, name_widths);
                let avail = (plot_end - name_x - st.name_gap).max(0.0);
                let name_max = st.stacked_name_max.min(ratio(st.ordered_name_room_ratio).max(st.stacked_name_narrow));
                let desired = if widest > 0.0 { (widest + st.ordered_name_pad).ceil() } else { ratio(st.stacked_name_ratio) };
                g.name_w = fit_name_plot(avail, st.stacked_name_narrow.min(name_max), desired, name_max, st.min_plot);
            } else {
                g.name_w = 0.0;
            }
            g.plot_left = if g.name_w > 0.0 { name_x + g.name_w + st.name_gap } else { left };
            g.plot_right = plot_end.max(g.plot_left + st.min_plot);
        }
        Form::Split => {
            let narrow = w < st.split_narrow_below;
            let side = if narrow { st.split_name_narrow } else { clamp(ratio(st.split_name_ratio), st.split_name_min, st.split_name_max) };
            let val = if narrow { st.split_value_narrow } else { st.split_value };
            let half = f32::midpoint(st.centre_gap, 0.0).round();
            g.name_w = side;
            g.plot_left = name_x + side + st.split_gap;
            g.plot_right = (g.centre - half - val).max(g.plot_left + st.split_min_plot);
            g.gutter_left = val;
            g.gutter_right = val;
            g.right_plot_left = g.centre + half + val;
            g.right_name_w = side;
            g.right_name_x = right - media_w - media_gap - side;
            g.right_plot_right = (g.right_name_x - st.split_gap).max(g.right_plot_left + st.split_min_plot);
        }
        Form::StackedPair => {
            let narrow = w < st.stacked_pair_narrow_below;
            g.show_readout = any_readout;
            g.readout_w = if g.show_readout { if narrow { st.stacked_pair_readout_narrow } else { st.stacked_pair_readout } } else { 0.0 };
            g.readout_x = right - g.readout_w;
            let plot_end = g.readout_x - if g.show_readout { st.net_gap } else { 0.0 };
            let widest = sample_name_width(t, cols.name, shown, sample, st.name_font, cx, name_widths);
            let avail = (plot_end - name_x - st.name_gap).max(0.0);
            let min = if narrow { st.stacked_pair_name_narrow } else { st.stacked_pair_name_min };
            let name_max = st.stacked_pair_name_max.min(ratio(st.ordered_name_room_ratio).max(min));
            let desired = if widest > 0.0 { (widest + st.ordered_name_pad).ceil() } else { ratio(st.stacked_pair_name_ratio) };
            g.name_w = fit_name_plot(avail, min.min(name_max), desired, name_max, st.min_plot);
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = plot_end.max(g.plot_left + st.min_plot);
        }
        Form::Paired => {
            let narrow = w < st.paired_narrow_below;
            let gutter_cap = if narrow { st.paired_gutter_narrow } else { st.paired_gutter };
            let measured_l = sample_value_gutter(t, cols.left, shown, sample, cx);
            let measured_r = sample_value_gutter(t, cols.right, shown, sample, cx);
            g.gutter_left = measured_l.ceil().clamp(st.paired_gutter_min, gutter_cap);
            g.gutter_right = measured_r.ceil().clamp(st.paired_gutter_min, gutter_cap);
            g.show_readout = !narrow && any_readout;
            g.readout_w = if g.show_readout { st.paired_readout } else { 0.0 };
            g.readout_x = right - g.readout_w;
            let plot_end = if g.show_readout { g.readout_x - st.paired_readout_gap } else { right };
            let widest = sample_name_width(t, cols.name, shown, sample, st.name_font, cx, name_widths);
            let avail = (plot_end - name_x - st.name_gap).max(0.0);
            let min_plot = st.paired_min_plot.max(g.gutter_left + g.gutter_right + st.min_bar + st.min_bar);
            let name_max = st.paired_name_max.min(ratio(st.paired_name_room_ratio).max(st.paired_name_narrow));
            let name_min = st.paired_name_narrow.min(name_max);
            let desired = if widest > 0.0 { (widest + st.ordered_name_pad).ceil() } else { ratio(st.paired_name_ratio) };
            g.name_w = fit_name_plot(avail, name_min, desired, name_max, min_plot);
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = plot_end.max(g.plot_left + st.paired_min_plot);
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
        Form::Race => {
            let widest = sample_name_width(t, cols.name, shown, sample, st.name_font, cx, name_widths);
            let desired = if widest > 0.0 { clamp((widest + st.ordered_name_pad).ceil(), st.name_width, st.ordered_name_max) } else { clamp(ratio(st.ordered_name_ratio), st.name_width, st.ordered_name_max) };
            let room = ratio(st.ordered_name_room_ratio).max(st.ordered_name_room_min);
            g.name_w = desired.min(room);
            g.plot_left = name_x + g.name_w + st.name_gap;
            if any_readout {
                g.show_readout = w >= st.readout_narrow_below;
                let cap = st.readout_max.min(ratio(st.readout_max_ratio));
                g.readout_w = if g.show_readout { clamp(readout_width(t, cols, shown, cx).ceil(), st.readout_min, cap) } else { 0.0 };
                g.readout_x = right - g.readout_w;
                g.plot_right = if g.show_readout { g.readout_x - st.name_gap } else { (g.readout_x).max(g.plot_left + st.min_plot) };
                if g.show_readout {
                    g.name_w = g.name_w.min((g.plot_right - st.min_plot - name_x - st.name_gap).max(0.0));
                    g.plot_left = name_x + g.name_w + st.name_gap;
                }
            } else {
                g.value_inside = w < st.value_inside_below;
                g.gutter_right = if g.value_inside { 0.0 } else { st.value_gap + st.value_slot };
                g.plot_right = (right - g.gutter_right).max(g.plot_left + st.min_plot);
            }
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
    }
    if g.name_w > 0.0
        && let Some(nc) = cols.name
        && (cols.short.is_some() || cols.country.is_some())
    {
        let name_style = cx.ty(st.name_font);
        let rows: Vec<usize> = (0..shown).collect();
        g.use_tags = use_alt_for_group_with(
            &rows,
            sample,
            |&i| {
                if alt_of(t, cols, i).is_none() {
                    return 0;
                }
                t.cell(i, nc).text().and_then(TextValue::text).map_or(0, |x| x.as_str().len())
            },
            |&i| {
                let _ = alt_of(t, cols, i)?;
                let text = t.cell(i, nc).text()?;
                let f = name_of(text);
                if f.look.is_missing() {
                    return Some(true);
                }
                Some(cx.text.width(&f.drawn, &name_style) <= g.name_w)
            },
        );
    }
    g
}

fn alt_of<'t>(t: &'t Table, cols: &Cols, i: usize) -> Option<&'t str> {
    let text = |c: Option<usize>| cell(t, i, c).text().and_then(TextValue::text).map(|x| x.as_str()).filter(|s| !s.is_empty());
    text(cols.short).or_else(|| text(cols.country))
}

struct Row<'a, 'b> {
    cx: &'a Ctx<'b>,
    height: f32,
    mid: f32,
    marks: Vec<Mark>,
    labels: Vec<Rect>,
    areas: Vec<(BarTarget, Rect)>,
    entering: Vec<(Arc<str>, Arc<str>)>,
}

impl Row<'_, '_> {
    fn text(&mut self, axis: Option<usize>, x: Tween<f32>, text: ShapedText, ink: Color, settled: (f32, f32)) {
        self.label(axis, x, 0.0, text, ink, settled);
    }

    fn label(&mut self, axis: Option<usize>, x: Tween<f32>, dy: f32, text: ShapedText, ink: Color, settled: (f32, f32)) {
        let y = baseline(0.0, self.height, &text) + dy;
        self.labels.push(Rect::new(settled.0, y - text.ascent, settled.1, y + text.descent));
        self.marks.push(Mark::Text { axis, origin: Tween::new(Point::new(x.from, y), Point::new(x.to, y)), text, ink });
    }

    fn plain(&mut self, x: f32, text: ShapedText, ink: Color) {
        let y = baseline(0.0, self.height, &text);
        self.marks.push(Mark::Text { axis: None, origin: Tween::from(Point::new(x.round(), y)), text, ink });
    }

    fn at(&mut self, x: f32, dy: f32, text: ShapedText, ink: Color) {
        let y = baseline(0.0, self.height, &text) + dy;
        self.marks.push(Mark::Text { axis: None, origin: Tween::from(Point::new(x.round(), y)), text, ink });
    }

    fn bar_y(&self, bar_h: f32) -> f32 {
        (self.mid - f32::midpoint(bar_h, 0.0)).round()
    }

    fn shows(&mut self, field: Field, look: Look) {
        self.marks.push(Mark::Shown { field, shown: Shown::of(look) });
    }

    fn shows_as(&mut self, field: Field, shown: Shown) {
        self.marks.push(Mark::Shown { field, shown });
    }

    fn tab_px_at(&mut self, x: f32, dy: f32) {
        let t = &self.cx.styles.table;
        let y0 = (self.mid + dy - f32::midpoint(t.partial_tab_h, 0.0)).round();
        self.marks.push(Mark::Hatch { axis: None, rect: Tween::from(Rect::new(x, y0, x + t.partial_tab_w, y0 + t.partial_tab_h)) });
    }

    fn tab_px(&mut self, x: f32) {
        self.tab_px_at(x, 0.0);
    }

    fn tab_on(&mut self, axis: usize, a: &AxisPlace, x: Tween<f32>) {
        let t = &self.cx.styles.table;
        let y0 = (self.mid - f32::midpoint(t.partial_tab_h, 0.0)).round();
        let w = a.data(t.partial_tab_w);
        let at = |x: f32| Rect::new(x, y0, x + w, y0 + t.partial_tab_h);
        self.marks.push(Mark::Hatch { axis: Some(axis), rect: Tween::new(at(x.from), at(x.to)) });
    }

    fn readout(&mut self, said: &Said<'_>, g: &Geo) {
        let cx = self.cx;
        let st = &cx.styles.bars;
        let tab = &cx.styles.table;
        let mut x = g.readout_x + g.readout_w;
        let ink = |f: &Formatted, own: Color| if f.look.is_missing() { cx.ink(st.missing_ink) } else { own };
        let qualified = |f: &Formatted| matches!(f.look, Look::Partial | Look::AtLeast);
        if let Some(s) = said.shortfall.map(text_of) {
            let shaped = cx.shape(&s.drawn, TypeRole::Data, None);
            x -= shaped.width;
            self.plain(x, shaped, ink(&s, cx.ink(st.negative_ink)));
            if qualified(&s) {
                x -= st.partial_tab_gap + tab.partial_tab_w;
                self.tab_px(x);
            }
            x -= st.readout_shortfall_gap;
        }
        if let Some(n) = said.note.map(text_of) {
            let shaped = cx.shape(&n.drawn, TypeRole::Body, None);
            x -= shaped.width;
            self.plain(x, shaped, ink(&n, cx.ink(st.secondary_ink)));
            if qualified(&n) {
                x -= st.partial_tab_gap + tab.partial_tab_w;
                self.tab_px(x);
            }
            x -= st.readout_part_gap;
        }
        if let Some(p) = said.primary.map(text_of) {
            let room = if qualified(&p) { st.partial_tab_gap + tab.partial_tab_w } else { 0.0 };
            let shaped = cx.shape(&p.drawn, TypeRole::Data, Some((x - g.readout_x - room).max(0.0)));
            let w = shaped.width;
            self.text(None, Tween::from((x - w).round()), shaped, ink(&p, cx.ink(st.primary_ink)), (x - w, x));
            if qualified(&p) {
                self.tab_px(x - w - st.partial_tab_gap - tab.partial_tab_w);
            }
        }
    }

    fn side_readout(&mut self, said: &Said<'_>, g: &Geo, role: TypeRole, own: Color) {
        let Some(p) = said.primary.map(text_of) else { return };
        let cx = self.cx;
        let st = &cx.styles.bars;
        let tab = &cx.styles.table;
        let qualified = matches!(p.look, Look::Partial | Look::AtLeast);
        let room = if qualified { st.partial_tab_gap + tab.partial_tab_w } else { 0.0 };
        let shaped = cx.shape(&p.drawn, role, Some((g.readout_w - room).max(0.0)));
        let x = g.readout_x + g.readout_w - shaped.width;
        let w = shaped.width;
        let ink = if p.look.is_missing() { cx.ink(st.missing_ink) } else { own };
        self.text(None, Tween::from(x.round()), shaped, ink, (x, x + w));
        if qualified {
            self.tab_px(x - st.partial_tab_gap - tab.partial_tab_w);
        }
        self.shows_as(Field::Readout, said.shown());
    }

    fn partial_on(&mut self, a: &AxisPlace, rect: Tween<Rect>) {
        let tab = &self.cx.styles.table;
        if a.px(rect.from.x1) - a.px(rect.from.x0) >= tab.partial_tab_w {
            self.marks.push(Mark::Hatch { axis: Some(0), rect });
        } else {
            let t = self.cx.styles.bars.partial_tab_gap;
            self.tab_on(0, a, Tween::new(rect.from.x0 + a.data(t), rect.to.x0 + a.data(t)));
        }
    }

    fn missing(&mut self, slot: Rect, label: &Formatted, right: bool) {
        let stub = missing_stub(slot, label, right, self.cx);
        if let Some(rect) = stub.hatch {
            self.marks.push(Mark::Hatch { axis: None, rect: Tween::from(rect) });
        }
        if let Some((x, text, ink)) = stub.words {
            self.plain(x, text, ink);
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "one row placement reads every part of the layout once")]
fn place(
    model: &BarsModel,
    cols: &Cols,
    next_rows: &Option<(&Table, Cols, &BarsSpec)>,
    i: usize,
    (top, height): (f32, f32),
    body: Rect,
    g: &Geo,
    axes: &[AxisPlace],
    bar_h: f32,
    state: &BarsState,
    cx: &Ctx<'_>,
    earlier: Option<Placed>,
) -> Placed {
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let key = t.rows()[i].key.clone();
    let mid = f32::midpoint(height, 0.0);
    let mut r = Row { cx, height, mid, marks: Vec::new(), labels: Vec::new(), areas: Vec::new(), entering: Vec::new() };
    let band = Rect::new(body.x0, 0.0, body.x1, height);

    if is_section(t, cols, i) {
        let label = cell(t, i, cols.section).text().map(name_of).map(|f| f.drawn).unwrap_or_default();
        let text = cx.shape(&label, TypeRole::Label, Some(g.right - g.name_x));
        r.plain(g.left, text, cx.ink(st.secondary_ink));
        let ids = Ids::of(&key);
        let spoken = Spoken { name: label, printed: String::new(), spoken: String::new() };
        return Placed { index: i, key, top, height, marks: r.marks, labels: Vec::new(), areas: Vec::new(), entering: Vec::new(), spoken, section: true, axes: 0, head: 0, name_missing: false, art: None, opp_art: None, ids, head_stamp: Stamp::fresh(), stamp: Stamp::fresh() };
    }

    let ink = cx.ink(st.primary_ink);
    let dark_ink = if cx.tokens.mode == Mode::Dark { cx.ink(ColourRole::SurfaceCanvas) } else { ink };
    let muted = cx.ink(st.secondary_ink);
    let colour = cell(t, i, cols.paint).paint().map_or_else(|| cx.ink(st.missing_mark), |p| p.resolve(cx.tokens));
    let (head_stamp, name_missing, spoken_name, art_unshown) = match earlier {
        Some(p) => {
            r.marks = p.marks;
            r.marks.truncate(p.head);
            (p.head_stamp, p.name_missing, p.spoken.name, p.art)
        }
        None => {
            let hovered = state.list.hover.as_ref().is_some_and(|h| h.row() == &key);
            let followed = spec.followed.as_ref() == Some(&key);
            let focused = state.list.keyboard && state.list.focus.as_ref().is_some_and(|f| f.row() == &key);
            if followed {
                r.marks.push(Mark::Band { rect: band, role: st.selected_band });
            } else if hovered {
                r.marks.push(Mark::Band { rect: band, role: st.hover_band });
            }
            if focused {
                r.marks.push(Mark::Focus { rect: band });
            }
            if spec.form == Form::Net && i + 1 < t.len() {
                r.marks.push(Mark::Rule { rect: Rect::new(g.left, height - cx.hairline(), g.right, height), role: st.row_rule });
            }
            let who_name = cell(t, i, cols.name).text().map(name_of);
            let name_missing = who_name.as_ref().is_some_and(|n| n.look.is_missing());
            if let Some(rank) = cell(t, i, cols.rank).int() {
                let text = cx.shape(&rank.to_string(), st.rank_font, None);
                r.plain(g.rank_x + st.rank_width - text.width, text, cx.ink(st.rank_ink));
                r.shows_as(Field::Rank, Shown::Exact);
            } else if spec.ranks && spec.unranked.is_some() {
                r.shows_as(Field::Rank, Shown::Withheld);
            }
            let mut art_unshown = None;
            if let Some(a) = cell(t, i, cols.art).art() {
                let fr = Rect::from_size(g.media_x, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                r.marks.push(Mark::Art { rect: fr, art: a.clone() });
                art_unshown = widget_core::art::unshown(a, cx);
                if art_unshown.is_some() {
                    r.shows_as(Field::Art, Shown::Missing);
                }
            }
            let spoken_name = match who_name {
                Some(f) => {
                    if g.name_w > 0.0 {
                        let tag = (!name_missing).then(|| alt_of(t, cols, i)).flatten();
                        let shaped = cx.fit_group_label(&f.drawn, tag, g.use_tags, st.name_font, g.name_w);
                        r.plain(g.name_x, shaped, if name_missing { muted } else { ink });
                        r.shows(Field::Name, f.look);
                    }
                    f.spoken
                }
                None => String::new(),
            };
            (Stamp::fresh(), name_missing, spoken_name, art_unshown)
        }
    };
    let head = r.marks.len();
    let bar_colour = if name_missing { cx.ink(st.missing_mark) } else { colour };
    let mut spoken = Spoken { name: spoken_name, printed: String::new(), spoken: String::new() };

    let later = next_rows.as_ref().and_then(|(nt, nc, ns)| {
        let j = match nt.rows().get(i) {
            Some(r) if r.key == key => i,
            _ => nt.position(&key)?,
        };
        Some(compose(nt, nc, ns, j))
    });
    let mut facts = compose(t, cols, spec, i);
    facts.art = art_unshown.clone();
    facts.opp_art = cell(t, i, cols.opp_art).art().and_then(|a| widget_core::art::unshown(a, cx));
    let split_next = later.as_ref().is_some_and(|n| tweens(&facts, n));
    let next_table = next_rows.as_ref().map_or(t, |(nt, _, _)| *nt);
    let radius = cx.radius(st.bar_radius).min(bar_h * st.bar_radius_cap_ratio);
    let value_style = st.value_font;
    let tab = &cx.styles.table;
    let piece = |table: &Table, p: &Part<'_>, fraction: Option<f64>| Piece { key: p.key.clone(), paint: table.columns()[p.column].paint, fraction };

    match &facts.shape {
        Shape::Race { value, target, shortfall, parts } => {
            let a = axes[0];
            let next = later.as_ref().filter(|_| parts.is_empty() || split_next).and_then(|n| match &n.shape {
                Shape::Race { value, target, parts, .. } => Some((value, target, parts)),
                _ => None,
            });
            let f = value.text();
            if f.look.is_missing() {
                r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), f, false);
                r.shows(Field::Value, f.look);
            } else {
                let now = value.amount().unwrap_or(0.0).max(0.0);
                let then = next.and_then(|n| n.0.amount()).unwrap_or(now).max(0.0);
                let min = f64::from(a.data(st.min_bar));
                let len = |x: f64| if x > 0.0 { x.max(min) } else { 0.0 };
                let by = r.bar_y(bar_h);
                if !parts.is_empty() && facts.withheld.is_none() {
                    let of = |total: f64| move |p: &Part<'_>| p.count.amount().map(|m| if total > 0.0 { (m.max(0.0) / total).clamp(0.0, 1.0) } else { 0.0 });
                    let pieces: Vec<Piece> = parts.iter().map(|p| piece(t, p, of(now)(p))).collect();
                    let ends: Option<Vec<Piece>> = next.filter(|n| n.0.amount().is_some()).map(|n| n.2.iter().map(|p| piece(next_table, p, of(then)(p))).collect());
                    let (spans, end, unread) = spans(&pieces, len(now), ends.as_deref().map(|e| (e, len(then))));
                    let ends_at = (len(now), if ends.is_some() { len(then) } else { len(now) });
                    let rest = (unread || value.value().reason().is_some()) && (end.0 < ends_at.0 || end.1 < ends_at.1);
                    let gap = f64::from(a.data(st.segment_gap));
                    let count = spans.len();
                    for (k, s) in spans.iter().enumerate() {
                        let last = k + 1 == count && !rest;
                        let colour = s.paint.map_or(colour, |p| p.resolve(cx.tokens));
                        let rect = s.rect(by, bar_h, if last { 0.0 } else { gap });
                        r.marks.push(Mark::Bar { axis: 0, rect, colour, corners: if last { Corners::ROUND_RIGHT } else { Corners::SQUARE }, radius, sign: Sign::Any });
                        if let Some(p) = s.index.map(|k| &parts[k]) {
                            let look = p.count.text().look;
                            if matches!(look, Look::Partial | Look::AtLeast) {
                                r.partial_on(&a, rect);
                            }
                            r.shows(Field::Part(p.key.clone()), look);
                        }
                    }
                    if rest {
                        let rest = Tween::new(Rect::new(end.0 as f32, by, ends_at.0 as f32, by + bar_h), Rect::new(end.1 as f32, by, ends_at.1.max(end.1) as f32, by + bar_h));
                        r.marks.push(Mark::Hatch { axis: Some(0), rect: rest });
                        for p in parts.iter().filter(|p| p.count.amount().is_none()) {
                            r.shows(Field::Part(p.key.clone()), p.count.text().look);
                        }
                    }
                } else {
                    let rect = Tween::new(Rect::new(0.0, by, len(now) as f32, by + bar_h), Rect::new(0.0, by, len(then) as f32, by + bar_h));
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: bar_colour, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                    if facts.withheld.is_some() {
                        r.shows_as(Field::Composition, Shown::Withheld);
                    }
                    if facts.unsplit.is_some() {
                        r.marks.push(Mark::Hatch { axis: Some(0), rect });
                        r.shows_as(Field::Composition, Shown::Missing);
                    }
                }
                let mut end = Tween::new(len(now) as f32, len(then) as f32);
                let mut in_shortage = false;
                if let Some((need, n)) = target.as_ref().and_then(|t| t.amount().filter(|n| *n > 0.0).map(|n| (t, n))) {
                    let n_then = next.and_then(|x| x.1.as_ref()).and_then(|n| n.amount()).unwrap_or(n);
                    let (l0, l1) = (len(now), len(then));
                    let x = Tween::new(n as f32, n_then as f32);
                    if n > l0 || n_then > l1 {
                        in_shortage = n > l0;
                        let opening = Tween::new(Rect::new(l0 as f32, by, n.max(l0) as f32, by + bar_h), Rect::new(l1 as f32, by, n_then.max(l1) as f32, by + bar_h));
                        r.marks.push(Mark::Bar { axis: 0, rect: opening, colour: cx.ink(st.need_mark).with_alpha(st.need_fill_opacity), corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                        r.marks.push(Mark::Outline { axis: 0, rect: opening, colour: cx.ink(st.negative_mark), width: st.paired_outline, radius, corners: Corners::ROUND_RIGHT });
                        r.marks.push(Mark::Tick { axis: 0, x, y0: by + radius, y1: by + bar_h - radius, width: st.target_tick, colour: cx.ink(st.negative_mark) });
                        if let Some(s) = shortfall {
                            let look = s.text().look;
                            if matches!(look, Look::Partial | Look::AtLeast) {
                                r.marks.push(Mark::Hatch { axis: Some(0), rect: opening });
                            }
                            r.shows(Field::Shortfall, look);
                        }
                    } else if n < l0 || n_then < l1 {
                        r.marks.push(Mark::Tick { axis: 0, x, y0: by - st.target_overhang, y1: by + bar_h + st.target_overhang, width: st.target_tick, colour: ink });
                    }
                    let look = need.text().look;
                    if matches!(look, Look::Partial | Look::AtLeast) {
                        let past = a.data(st.target_tick + st.partial_tab_gap);
                        let t = &cx.styles.table;
                        let y0 = by - st.target_overhang - t.partial_tab_h;
                        let at = |x: f32| Rect::new(x + past, y0, x + past + a.data(t.partial_tab_w), y0 + t.partial_tab_h);
                        r.marks.push(Mark::Hatch { axis: Some(0), rect: Tween::new(at(x.from), at(x.to)) });
                    }
                    r.shows(Field::Target, look);
                    end = Tween::new(end.from.max(x.from), end.to.max(x.to));
                }
                let qualified = matches!(f.look, Look::Partial | Look::AtLeast);
                if g.show_readout && facts.readout.joined().is_some() {
                    r.readout(&facts.readout, g);
                    r.shows_as(Field::Readout, facts.readout.shown());
                    if qualified {
                        let past = a.data(st.partial_tab_gap);
                        r.tab_on(0, &a, end.map(|e| e + past));
                    }
                } else {
                    let text = cx.shape(&f.drawn, value_style, None);
                    let label_w = text.width;
                    let end_px = a.px(end.from);
                    let tab_room = if qualified { st.partial_tab_gap + tab.partial_tab_w } else { 0.0 };
                    let outside = !g.value_inside && end_px + st.value_gap + label_w + tab_room <= g.right;
                    let lead = if f.look == Look::Zero { muted } else { ink };
                    if outside || end_px - g.plot_left < label_w + tab_room + st.value_inside_pad + st.value_inside_pad {
                        let shifted = widget_core::ctx::shifted(text, st.value_gap);
                        let x0 = end_px + st.value_gap;
                        r.text(Some(0), end, shifted, lead, (x0, x0 + label_w));
                        if qualified {
                            let past = a.data(st.value_gap + label_w + st.partial_tab_gap);
                            r.tab_on(0, &a, end.map(|e| e + past));
                        }
                    } else {
                        let on = if in_shortage { ink } else { readable_on(bar_colour, cx.ink(ColourRole::TextOnAccent), dark_ink) };
                        let shifted = widget_core::ctx::shifted(text, -(label_w + st.value_inside_pad));
                        let x1 = end_px - st.value_inside_pad;
                        r.text(Some(0), end, shifted, on, (x1 - label_w, x1));
                        if qualified {
                            let before = a.data(st.value_inside_pad + label_w + st.partial_tab_gap + tab.partial_tab_w);
                            r.tab_on(0, &a, end.map(|e| e - before));
                        }
                    }
                }
                r.shows(Field::Value, f.look);
            }
            r.areas.push((BarTarget::Row(key.clone()), band));
        }
        Shape::Shares { whole, parts } => {
            let wf = whole.text();
            let by = r.bar_y(bar_h);
            let plot = Rect::new(g.plot_left, by, g.plot_right, by + bar_h);
            r.areas.push((BarTarget::Row(key.clone()), band));
            let wn = whole.amount().filter(|w| *w > 0.0);
            if wf.look.is_missing() || facts.withheld.is_some() || facts.unsplit.is_some() {
                let signed = !wf.look.is_missing();
                let words = match facts.withheld.as_ref().or(facts.unsplit.as_ref()) {
                    Some(reason) if !signed => formatted(&Value::NotApplicable(reason.clone()), &Format::Integer),
                    _ => wf.clone(),
                };
                r.marks.push(Mark::Hatch { axis: None, rect: Tween::from(plot) });
                if signed || !g.show_readout || facts.readout.primary.is_none() {
                    let shaped = cx.shape(&words.drawn, TypeRole::Label, Some(plot.width()));
                    let (x, w) = (plot.centre().x - f32::midpoint(shaped.width, 0.0), shaped.width);
                    r.plain(x, shaped, if signed { ink } else { cx.ink(st.missing_ink) });
                    if signed && matches!(wf.look, Look::Partial | Look::AtLeast) {
                        r.tab_px(x + w + st.partial_tab_gap);
                    }
                }
                if facts.withheld.is_some() {
                    r.shows_as(Field::Composition, Shown::Withheld);
                }
                if facts.unsplit.is_some() {
                    r.shows_as(Field::Composition, Shown::Missing);
                }
                if signed || (facts.withheld.is_none() && facts.unsplit.is_none()) {
                    r.shows(Field::Whole, wf.look);
                }
            } else if wn.is_none() {
                if matches!(wf.look, Look::Partial | Look::AtLeast) {
                    r.marks.push(Mark::Hatch { axis: None, rect: Tween::from(plot) });
                } else {
                    r.marks.push(Mark::Bar { axis: 0, rect: Tween::from(Rect::new(0.0, by, 1.0, by + bar_h)), colour: cx.ink(st.track_ground), corners: Corners::ROUND, radius, sign: Sign::Any });
                }
                r.shows(Field::Whole, wf.look);
            } else {
                let a = axes[0];
                let pieces: Vec<Piece> = parts.iter().map(|p| piece(t, p, p.share.as_ref().and_then(Share::fraction))).collect();
                let next_parts = later.as_ref().filter(|_| split_next).and_then(|n| match &n.shape {
                    Shape::Shares { parts, .. } => Some(parts),
                    _ => None,
                });
                let ends: Option<Vec<Piece>> = next_parts.map(|parts| parts.iter().map(|p| piece(next_table, p, p.share.as_ref().and_then(Share::fraction))).collect());
                let (spans, end, unread) = spans(&pieces, 1.0, ends.as_deref().map(|e| (e, 1.0)));
                let rest = (unread || whole.value().reason().is_some()) && (end.0 < 1.0 || end.1 < 1.0);
                let gap = f64::from(a.data(st.segment_gap));
                let count = spans.len();
                for (k, s) in spans.iter().enumerate() {
                    let (first, last) = (k == 0, k + 1 == count && !rest);
                    let pc = s.paint.map_or(colour, |p| p.resolve(cx.tokens));
                    let corners = match (first, last) {
                        (true, true) => Corners::ROUND,
                        (true, false) => Corners::ROUND_LEFT,
                        (false, true) => Corners::ROUND_RIGHT,
                        (false, false) => Corners::SQUARE,
                    };
                    let rect = s.rect(by, bar_h, if last { 0.0 } else { gap });
                    let Some(p) = s.index.map(|k| &parts[k]) else {
                        let entering = next_parts.zip(s.then).map(|(n, k)| &n[k]);
                        if let Some(q) = entering {
                            r.entering.push((q.key.clone(), Arc::from(q.count.label)));
                        }
                        r.marks.push(Mark::Own(entering.map(|q| BarTarget::Part(key.clone(), q.key.clone()))));
                        r.marks.push(Mark::Bar { axis: 0, rect, colour: pc, corners, radius, sign: Sign::Any });
                        r.marks.push(Mark::Own(None));
                        continue;
                    };
                    r.marks.push(Mark::Own(Some(BarTarget::Part(key.clone(), p.key.clone()))));
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: pc, corners, radius, sign: Sign::Any });
                    let (x0, x1) = (s.from.0 as f32, s.from.1 as f32);
                    if let Some(share) = &p.share {
                        let px = a.px(x1) - a.px(x0);
                        let st_ = share.text();
                        if matches!(st_.look, Look::Partial | Look::AtLeast) {
                            r.partial_on(&a, rect);
                        }
                        if px >= st.segment_label_min {
                            let label_ink = readable_on(pc, cx.ink(ColourRole::TextOnAccent), dark_ink);
                            let full = format!("{} {}", p.count.label, st_.drawn);
                            for candidate in [&full, &st_.drawn] {
                                let shaped = cx.shape(candidate, TypeRole::Label, None);
                                if shaped.width <= px - st.segment_label_pad - st.segment_label_pad {
                                    let w = shaped.width;
                                    let start = Tween::new(s.from.0 as f32, s.to.0 as f32);
                                    let shifted = widget_core::ctx::shifted(shaped, st.segment_label_pad);
                                    let x0 = a.px(start.from) + st.segment_label_pad;
                                    r.text(Some(0), start, shifted, label_ink, (x0, x0 + w));
                                    break;
                                }
                            }
                        }
                        r.shows(Field::Share(p.key.clone()), st_.look);
                    }
                    r.marks.push(Mark::Own(None));
                }
                if rest {
                    r.marks.push(Mark::Hatch { axis: Some(0), rect: Tween::new(Rect::new(end.0 as f32, by, 1.0, by + bar_h), Rect::new(end.1 as f32, by, 1.0, by + bar_h)) });
                    for p in parts.iter().filter(|p| p.share.as_ref().and_then(Share::fraction).is_none()) {
                        r.shows(Field::Part(p.key.clone()), p.count.text().look);
                    }
                }
                r.shows(Field::Whole, wf.look);
            }
            if g.show_readout {
                r.side_readout(&facts.readout, g, TypeRole::Data, muted);
            }
        }
        Shape::Sides { left, right } => {
            let next = later.as_ref().and_then(|n| match &n.shape {
                Shape::Sides { left, right } => Some((left, right)),
                _ => None,
            });
            let (lf, rf) = (left.text(), right.text());
            let l_now = left.amount().unwrap_or(0.0).max(0.0) as f32;
            let r_now = right.amount().unwrap_or(0.0).max(0.0) as f32;
            let l_later = next.and_then(|n| n.0.amount()).map_or(l_now, |v| v.max(0.0) as f32);
            let r_later = next.and_then(|n| n.1.amount()).map_or(r_now, |v| v.max(0.0) as f32);
            if spec.form == Form::Paired {
                let by = r.bar_y(bar_h);
                let left_fill = mix(bar_colour, cx.ink(ColourRole::GlassPanelFlat), st.left_tint_ratio);
                for (side, axis, f, now, later, fill) in [(Side::Left, 0usize, lf, l_now, l_later, left_fill), (Side::Right, 1usize, rf, r_now, r_later, bar_colour)] {
                    let field = if side == Side::Left { Field::Left } else { Field::Right };
                    let a = axes[axis];
                    let right_side = side == Side::Right;
                    if f.look.is_missing() {
                        let slot = if right_side { Rect::new(g.centre + st.value_gap, 0.0, g.plot_right, height) } else { Rect::new(g.plot_left, 0.0, g.centre - st.value_gap, height) };
                        r.missing(slot, f, !right_side);
                        r.shows(field, f.look);
                    } else {
                        let min = a.data(st.min_bar);
                        let len = |x: f32| if x > 0.0 { x.max(min) } else { 0.0 };
                        if now > 0.0 || later > 0.0 {
                            let rect = Tween::new(Rect::new(0.0, by, len(now), by + bar_h), Rect::new(0.0, by, len(later), by + bar_h));
                            r.marks.push(Mark::Bar { axis, rect, colour: fill, corners: if right_side { Corners::ROUND_RIGHT } else { Corners::ROUND_LEFT }, radius, sign: Sign::Any });
                            if !right_side {
                                r.marks.push(Mark::Outline { axis, rect, colour: bar_colour, width: st.paired_outline, radius, corners: Corners::ROUND_LEFT });
                            }
                        }
                        let text = cx.shape(&f.drawn, value_style, None);
                        let w = text.width;
                        let end = Tween::new(len(now), len(later));
                        let epx = a.px(end.from);
                        let lead = if f.look == Look::Zero { muted } else { ink };
                        if right_side {
                            let x0 = epx + st.value_gap;
                            r.text(Some(axis), end, widget_core::ctx::shifted(text, st.value_gap), lead, (x0, x0 + w));
                        } else {
                            let x1 = epx - st.value_gap;
                            r.text(Some(axis), end, widget_core::ctx::shifted(text, -(st.value_gap + w)), lead, (x1 - w, x1));
                        }
                        if matches!(f.look, Look::Partial | Look::AtLeast) {
                            let past = a.data(st.value_gap + w + st.partial_tab_gap);
                            r.tab_on(axis, &a, end.map(|e| e + past));
                        }
                        r.shows(field, f.look);
                    }
                }
                r.areas.push((BarTarget::Side(key.clone(), Side::Left), Rect::new(body.x0, 0.0, g.centre, height)));
                r.areas.push((BarTarget::Side(key.clone(), Side::Right), Rect::new(g.centre, 0.0, body.x1, height)));
            } else {
                let a = axes[0];
                let gap = st.stacked_pair_gap;
                let solid_y = (mid - bar_h - gap).round();
                let outline_y = (mid + gap).round();
                let min = a.data(st.min_bar);
                let len = |x: f32| if x > 0.0 { x.max(min) } else { 0.0 };
                if rf.look.is_missing() && lf.look.is_missing() {
                    r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), rf, false);
                    r.shows(Field::Right, rf.look);
                    r.shows(Field::Left, lf.look);
                } else {
                    for (f, now, later, y, solid, field) in [(rf, r_now, r_later, solid_y, true, Field::Right), (lf, l_now, l_later, outline_y, false, Field::Left)] {
                        if f.look.is_missing() {
                            r.marks.push(Mark::Hatch { axis: None, rect: Tween::from(Rect::from_size(g.plot_left, y, tab.partial_tab_h, bar_h)) });
                            r.shows(field, f.look);
                            continue;
                        }
                        let rect = Tween::new(Rect::new(0.0, y, len(now), y + bar_h), Rect::new(0.0, y, len(later), y + bar_h));
                        if now > 0.0 || later > 0.0 {
                            if solid {
                                r.marks.push(Mark::Bar { axis: 0, rect, colour: bar_colour, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                            } else {
                                r.marks.push(Mark::Outline { axis: 0, rect, colour: bar_colour, width: st.stacked_pair_outline, radius, corners: Corners::ROUND_RIGHT });
                            }
                        }
                        if matches!(f.look, Look::Partial | Look::AtLeast) {
                            let past = a.data(st.partial_tab_gap);
                            let y0 = (y + f32::midpoint(bar_h, -tab.partial_tab_h)).round();
                            let at = |e: f32| Rect::new(e + past, y0, e + past + a.data(tab.partial_tab_w), y0 + tab.partial_tab_h);
                            r.marks.push(Mark::Hatch { axis: Some(0), rect: Tween::new(at(len(now)), at(len(later))) });
                        }
                        r.shows(field, f.look);
                    }
                }
                r.areas.push((BarTarget::Row(key.clone()), band));
            }
            if g.show_readout {
                r.side_readout(&facts.readout, g, TypeRole::Data, ink);
            }
        }
        Shape::Split { ours, theirs, opponent } => {
            let same = later.as_ref().is_some_and(|n| facts.same_opponent(n));
            let next = later.as_ref().and_then(|n| match &n.shape {
                Shape::Split { ours, theirs, .. } => Some((ours.as_ref(), theirs.as_ref().filter(|_| same).map(|t| &t.1))),
                _ => None,
            });
            if let Some(v) = ours {
                let lf = v.text();
                if lf.look.is_missing() {
                    r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), lf, true);
                    r.shows(Field::Ours, lf.look);
                } else {
                    let now = v.amount().unwrap_or(0.0).max(0.0) as f32;
                    let later = next.and_then(|n| n.0).and_then(Fact::amount).map_or(now, |x| x.max(0.0) as f32);
                    let by = r.bar_y(bar_h);
                    r.marks.push(Mark::Bar { axis: 0, rect: Tween::new(Rect::new(0.0, by, now, by + bar_h), Rect::new(0.0, by, later, by + bar_h)), colour: bar_colour, corners: Corners::ROUND_LEFT, radius, sign: Sign::Any });
                    let text = cx.shape(&lf.drawn, value_style, None);
                    let x1 = g.centre - st.split_value_inset;
                    let w = text.width;
                    r.text(None, Tween::from((x1 - w).round()), text, if lf.look == Look::Zero { muted } else { ink }, (x1 - w, x1));
                    if matches!(lf.look, Look::Partial | Look::AtLeast) {
                        r.tab_px(x1 - w - st.partial_tab_gap - tab.partial_tab_w);
                    }
                    r.shows(Field::Ours, lf.look);
                }
                r.areas.push((BarTarget::Row(key.clone()), Rect::new(body.x0, 0.0, g.centre, height)));
            }
            if let Some((oname, v)) = theirs {
                let of = v.text();
                let oname = oname.map(name_of);
                let opaint = cell(t, i, cols.opp_paint).paint().map_or(colour, |p| p.resolve(cx.tokens));
                if of.look.is_missing() {
                    r.missing(Rect::new(g.right_plot_left, 0.0, g.right_plot_right, height), of, false);
                    r.shows(Field::Theirs, of.look);
                } else {
                    let now = v.amount().unwrap_or(0.0).max(0.0) as f32;
                    let later = next.and_then(|n| n.1).and_then(Fact::amount).map_or(now, |x| x.max(0.0) as f32);
                    let by = r.bar_y(bar_h);
                    r.marks.push(Mark::Bar { axis: 1, rect: Tween::new(Rect::new(0.0, by, now, by + bar_h), Rect::new(0.0, by, later, by + bar_h)), colour: opaint, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                    let text = cx.shape(&of.drawn, value_style, None);
                    let x0 = g.centre + st.split_value_inset;
                    let w = text.width;
                    r.text(None, Tween::from(x0.round()), text, if of.look == Look::Zero { muted } else { ink }, (x0, x0 + w));
                    if matches!(of.look, Look::Partial | Look::AtLeast) {
                        r.tab_px(x0 + w + st.partial_tab_gap);
                    }
                    r.shows(Field::Theirs, of.look);
                }
                if let Some(n) = &oname {
                    let shaped = cx.fit_label(&n.drawn, st.name_font, g.right_name_w);
                    r.plain(g.right_name_x + g.right_name_w - shaped.width, shaped, if n.look.is_missing() { muted } else { ink });
                }
                if let Some(a) = cell(t, i, cols.opp_art).art() {
                    let fr = Rect::from_size(g.right - g.media_w, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                    r.marks.push(Mark::Art { rect: fr, art: a.clone() });
                    if facts.opp_art.is_some() {
                        r.shows_as(Field::OpponentArt, Shown::Missing);
                    }
                }
                r.areas.push((BarTarget::Opponent(key.clone(), opponent.cloned()), Rect::new(g.centre, 0.0, body.x1, height)));
            }
        }
        Shape::Net { value, inflow, outflow, caption } => {
            let a = axes[0];
            let f = value.text();
            if f.look.is_missing() {
                r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), f, false);
                r.shows(Field::Value, f.look);
            } else {
                let now = value.amount().unwrap_or(0.0) as f32;
                let next = later.as_ref().and_then(|n| match &n.shape {
                    Shape::Net { value, .. } => value.amount(),
                    _ => None,
                });
                let later = next.map_or(now, |v| v as f32);
                let min = a.data(st.min_bar);
                let len = |x: f32| if x == 0.0 { 0.0 } else { x.signum() * x.abs().max(min) };
                let by = r.bar_y(bar_h);
                let rect = Tween::new(Rect::new(0.0, by, len(now), by + bar_h), Rect::new(0.0, by, len(later), by + bar_h));
                let negative_fill = cx.ink(st.negative_mark);
                if now * later < 0.0 {
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: bar_colour, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Positive });
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: negative_fill, corners: Corners::ROUND_LEFT, radius, sign: Sign::Negative });
                } else if now != 0.0 || later != 0.0 {
                    let negative = if now != 0.0 { now < 0.0 } else { later < 0.0 };
                    let (colour, corners) = if negative { (negative_fill, Corners::ROUND_LEFT) } else { (bar_colour, Corners::ROUND_RIGHT) };
                    r.marks.push(Mark::Bar { axis: 0, rect, colour, corners, radius, sign: Sign::Any });
                }
            }
            let right_edge = g.readout_x + g.readout_w;
            if !f.look.is_missing() {
                let tone = match value.amount() {
                    Some(n) if n < 0.0 => cx.ink(st.negative_ink),
                    Some(n) if n == 0.0 => muted,
                    _ => ink,
                };
                let text = cx.shape(&f.drawn, TypeRole::Data, Some(g.readout_w));
                let lift = if g.show_pair { -st.net_line_offset } else { 0.0 };
                let w = text.width;
                let x = (right_edge - w).round();
                r.label(None, Tween::from(x), lift, text, tone, (x, x + w));
                if matches!(f.look, Look::Partial | Look::AtLeast) {
                    r.tab_px_at(x - st.partial_tab_gap - tab.partial_tab_w, lift);
                }
                r.shows(Field::Value, f.look);
                if g.show_pair
                    && let Some(caption) = caption.map(text_of)
                {
                    let c = cx.shape(&caption.drawn, TypeRole::Label, Some(g.readout_w));
                    let x = right_edge - c.width;
                    r.at(x, st.net_line_offset, c, if caption.look.is_missing() { cx.ink(st.missing_ink) } else { muted });
                    if matches!(caption.look, Look::Partial | Look::AtLeast) {
                        r.tab_px_at(x - st.partial_tab_gap - tab.partial_tab_w, st.net_line_offset);
                    }
                    r.shows(Field::Caption, caption.look);
                }
            }
            if g.show_pair {
                for (column, fact, dy, field) in [(cols.inflow, inflow, -st.net_line_offset, Field::Inflow), (cols.outflow, outflow, st.net_line_offset, Field::Outflow)] {
                    let Some(c) = column else { continue };
                    let label = fact.as_ref().map_or_else(|| t.columns()[c].label.to_string(), |f| f.label.to_owned());
                    let lt = cx.shape(&label, TypeRole::Label, None);
                    r.at(g.pair_x, dy, lt, muted);
                    if let Some(pf) = fact {
                        let look = pf.text().look;
                        let vt = cx.shape(&pf.text().drawn, TypeRole::Data, None);
                        let x = g.pair_x + g.pair_w - vt.width;
                        r.at(x, dy, vt, ink);
                        if matches!(look, Look::Partial | Look::AtLeast) {
                            r.tab_px_at(x - st.partial_tab_gap - tab.partial_tab_w, dy);
                        }
                        r.shows(field, look);
                    }
                }
            }
            r.areas.push((BarTarget::Row(key.clone()), band));
        }
    }
    spoken.printed = printed(&facts, g.show_readout);
    spoken.spoken = facts.speech();
    if !drawable(&r.marks[head..], &r.labels, &r.areas) {
        r.marks.truncate(head);
        r.labels.clear();
        r.areas.retain(|(_, rect)| rect_finite(rect));
        let reason = Reason::new(UNDRAWABLE).expect("a fixed reason");
        let words = formatted(&Value::NotApplicable(reason), &Format::Integer);
        r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), &words, false);
        r.shows_as(Field::Composition, Shown::Withheld);
    }
    let ids = Ids::of(&key);
    let axes = axes_of(&r.marks);
    let opp_art = facts.opp_art.clone();
    Placed { index: i, key, top, height, marks: r.marks, labels: r.labels, areas: r.areas, entering: r.entering, spoken, section: false, axes, head, name_missing, art: art_unshown, opp_art, ids, head_stamp, stamp: Stamp::fresh() }
}

#[derive(Clone, Debug)]
struct Piece {
    key: Arc<str>,
    paint: Option<Paint>,
    fraction: Option<f64>,
}

struct Span {
    index: Option<usize>,
    then: Option<usize>,
    paint: Option<Paint>,
    from: (f64, f64),
    to: (f64, f64),
}

impl Span {
    fn rect(&self, by: f32, bar_h: f32, gap: f64) -> Tween<Rect> {
        let end = |(x0, x1): (f64, f64)| (x1 - gap).max(x0);
        Tween::new(Rect::new(self.from.0 as f32, by, end(self.from) as f32, by + bar_h), Rect::new(self.to.0 as f32, by, end(self.to) as f32, by + bar_h))
    }
}

fn spans(now: &[Piece], len_now: f64, next: Option<(&[Piece], f64)>) -> (Vec<Span>, (f64, f64), bool) {
    let mut order: Vec<(Option<usize>, Option<usize>)> = now.iter().enumerate().map(|(k, p)| (Some(k), next.and_then(|(n, _)| n.iter().position(|q| q.key == p.key)))).collect();
    if let Some((n, _)) = next {
        order.extend(n.iter().enumerate().filter(|(_, q)| !now.iter().any(|p| p.key == q.key)).map(|(k, _)| (None, Some(k))));
    }
    let unread = now.iter().any(|p| p.fraction.is_none());
    let len_next = next.map_or(len_now, |(_, l)| l);
    let (mut at_now, mut at_next) = (0.0f64, 0.0f64);
    let mut out = Vec::with_capacity(order.len());
    for (a, b) in order {
        let w_now = a.and_then(|k| now[k].fraction).unwrap_or(0.0);
        let known_now = a.is_none_or(|k| now[k].fraction.is_some());
        let w_next = match (next, b) {
            (None, _) => w_now,
            (Some((n, _)), Some(k)) => n[k].fraction.filter(|_| known_now).unwrap_or(w_now),
            (Some(_), None) => 0.0,
        };
        let (e_now, e_next) = ((at_now + w_now).min(1.0), (at_next + w_next).min(1.0));
        if w_now > 0.0 || w_next > 0.0 {
            let paint = a.and_then(|k| now[k].paint).or_else(|| next.and_then(|(n, _)| b.and_then(|k| n[k].paint)));
            out.push(Span { index: a, then: b, paint, from: (at_now * len_now, e_now * len_now), to: (at_next * len_next, e_next * len_next) });
        }
        at_now = e_now;
        at_next = e_next;
    }
    (out, (at_now * len_now, at_next * len_next), unread)
}

fn printed(f: &Facts<'_>, readout_shown: bool) -> String {
    match &f.shape {
        Shape::Race { value, .. } => match f.readout.printed().filter(|_| readout_shown) {
            Some(r) => r,
            None => value.text().drawn.clone(),
        },
        Shape::Shares { whole, parts } => {
            if whole.text().look.is_missing() {
                return whole.text().drawn.clone();
            }
            if f.withheld.is_some() || f.unsplit.is_some() {
                return whole.text().drawn.clone();
            }
            let drawn: Vec<String> = parts
                .iter()
                .filter(|p| p.count.amount().is_some_and(|m| m > 0.0))
                .filter_map(|p| p.share.as_ref().map(|s| format!("{} {}", p.count.label, s.text().drawn)))
                .collect();
            drawn.join(", ")
        }
        Shape::Sides { left, right } => format!("{} {}, {} {}", left.label, left.text().drawn, right.label, right.text().drawn),
        Shape::Split { ours, theirs, .. } => {
            let mut said: Vec<String> = ours.iter().map(|f| f.text().drawn.clone()).collect();
            if let Some((name, f)) = theirs {
                said.push(format!("{}: {}", name.map(|n| name_of(n).drawn).unwrap_or_default(), f.text().drawn));
            }
            said.join(", ")
        }
        Shape::Net { value, .. } => value.text().drawn.clone(),
    }
}


pub const ENTERING: &str = "This part has no reading at this hour; it first appears in the next reading.";

pub const UNDRAWABLE: &str = "This row's figures are too large or too small to draw.";

fn rect_finite(r: &Rect) -> bool {
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite())
}

pub(crate) fn drawable(marks: &[Mark], labels: &[Rect], areas: &[(BarTarget, Rect)]) -> bool {
    let tween = |t: &Tween<Rect>| rect_finite(&t.from) && rect_finite(&t.to);
    let mark = |m: &Mark| match m {
        Mark::Bar { rect, .. } | Mark::Outline { rect, .. } | Mark::Hatch { rect, .. } => tween(rect),
        Mark::Tick { x, y0, y1, .. } => [x.from, x.to, *y0, *y1].iter().all(|v| v.is_finite()),
        Mark::Text { origin, .. } => [origin.from, origin.to].iter().all(|p| p.x.is_finite() && p.y.is_finite()),
        Mark::Band { rect, .. } | Mark::Focus { rect } | Mark::Art { rect, .. } | Mark::Rule { rect, .. } => rect_finite(rect),
        Mark::Shown { .. } | Mark::Own(_) => true,
    };
    marks.iter().all(mark) && labels.iter().all(rect_finite) && areas.iter().all(|(_, r)| rect_finite(r))
}
