use std::sync::Arc;

use scene_marks::motion::{Decimal, nice_ceiling, ticks};
use scene_marks::{Color, Corners, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::{BarsStyle, ColourRole, Density, TypeRole};
use widget_core::ctx::{Ctx, baseline, mix, readable_on};
use widget_core::format::{FormatOptions, format_share_value, format_text};
use widget_core::model::{Cell, Paint, Row as TableRow, RowKey, Table};
use widget_core::paint::{LegendEntry, legend_height, missing_stub, tick_label};
use widget_core::Ratio;
use widget_core::format::NOT_APPLICABLE_LABEL;
use widget_core::value::Reason;
use widget_core::{Art, Format, Formatted, ListState, Look, Previous, Rows, TextValue, Value, format_value};

use crate::family::Bars;

use crate::model::{AxisChoice, BarsModel, Form, col};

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
    Opponent(RowKey),
}

impl BarTarget {
    pub fn row(&self) -> &RowKey {
        match self {
            BarTarget::Row(k) | BarTarget::Side(k, _) | BarTarget::Part(k, _) | BarTarget::Opponent(k) => k,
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
    format_value(v, format, &FormatOptions::default()).unwrap_or_else(|e| {
        let reason = Reason::new(format!("This figure cannot be printed: {e}.")).expect("a non-empty reason");
        format_value(&Value::NotApplicable(reason.clone()), format, &FormatOptions::default()).unwrap_or_else(|_| Formatted {
            look: Look::NotApplicable,
            drawn: NOT_APPLICABLE_LABEL.to_owned(),
            exact: NOT_APPLICABLE_LABEL.to_owned(),
            spoken: reason.as_str().to_owned(),
            reason: Some(reason),
        })
    })
}

pub fn share_text(part: &Value, whole: &Value) -> Option<Formatted> {
    let share: Value<Ratio> = part.share(whole).ok()?;
    format_share_value(&share, &FormatOptions::default()).ok()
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

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Band { rect: Rect, role: ColourRole },
    Focus { rect: Rect },
    Bar { axis: usize, rect: Tween<Rect>, colour: Color, corners: Corners, radius: f32 },
    Outline { axis: usize, rect: Tween<Rect>, colour: Color, width: f32, radius: f32 },
    Hatch { axis: Option<usize>, rect: Tween<Rect> },
    Tick { axis: usize, x: Tween<f32>, y0: f32, y1: f32, width: f32, colour: Color },
    Text { axis: Option<usize>, origin: Tween<Point>, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art },
    Rule { rect: Rect, role: ColourRole },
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
    pub hits: Vec<(BarTarget, Option<usize>, Rect)>,
    pub spoken: Spoken,
    pub section: bool,
    pub axes: u32,
    pub head: usize,
    pub name_missing: bool,
    pub ids: Ids,
    pub head_stamp: Stamp,
    pub stamp: Stamp,
}

impl PartialEq for Placed {
    fn eq(&self, o: &Self) -> bool {
        (self.index, &self.key, self.top, self.height, self.section, self.axes, self.head, self.name_missing)
            == (o.index, &o.key, o.top, o.height, o.section, o.axes, o.head, o.name_missing)
            && self.marks == o.marks
            && self.labels == o.labels
            && self.hits == o.hits
            && self.spoken == o.spoken
            && self.ids == o.ids
    }
}

fn axes_of(marks: &[Mark], hits: &[(BarTarget, Option<usize>, Rect)]) -> u32 {
    let mut used = 0u32;
    for m in marks {
        match m {
            Mark::Bar { axis, .. } | Mark::Outline { axis, .. } | Mark::Tick { axis, .. } | Mark::Text { axis: Some(axis), .. } | Mark::Hatch { axis: Some(axis), .. } => {
                used |= 1 << axis;
            }
            _ => {}
        }
    }
    for (_, axis, _) in hits {
        if let Some(a) = axis {
            used |= 1 << a;
        }
    }
    used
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
            BarTarget::Opponent(key)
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
                BarTarget::Part(_, part) => matches!(form, Form::Shares | Form::Stacked) && c.parts.iter().any(|&p| *t.columns()[p].key == **part),
                BarTarget::Side(..) => form == Form::Paired,
                BarTarget::Opponent(_) => form == Form::Split && held(c.opp_value),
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

fn same_row(a: Option<&TableRow>, b: Option<&TableRow>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.cells == b.cells,
        (None, None) => true,
        _ => false,
    }
}

fn row_at<'a>(t: &'a Table, hint: usize, key: &RowKey) -> Option<&'a TableRow> {
    match t.rows().get(hint) {
        Some(r) if r.key == *key => Some(r),
        _ => t.row(key),
    }
}

struct Reuse<'a> {
    model: &'a BarsModel,
    next: Option<&'a BarsModel>,
    next_columns: bool,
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
        let Some(before) = row_at(&self.model.rows, p.index, key) else { return Taken::Nothing };
        let now = &t.rows()[i];
        let head = p.height == height
            && (p.index + 1 < self.model.rows.len()) == (i + 1 < t.len())
            && [cols.rank, cols.art, cols.name, cols.section].iter().flatten().all(|&c| before.cells.get(c) == now.cells.get(c));
        if !head {
            return Taken::Nothing;
        }
        let whole = self.next_columns && same_row(Some(before), Some(now)) && same_row(next.and_then(|n| row_at(&n.rows, i, key)), self.next.and_then(|n| row_at(&n.rows, p.index, key)));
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
    let picks = [cols.name, cols.art, cols.opp_art, cols.readout, cols.note, cols.shortfall, cols.inflow];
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
    let (mut tops, mut visible, mut prior) = match previous {
        Some(Previous { model: pm, next: pn, state: ps, body: pb, layout: pl }) => {
            let BarsLayout { mut tops, visible: mut old, spare: mut fresh, geo, axes, ticks, caption, legend, chrome, row_height, bar_height, cols, rows_top, viewport, shown, name_widths, .. } = pl;
            tops.clear();
            fresh.clear();
            old.reverse();
            let same = pb == body && ps == state && pm.spec == model.spec && pm.rows.columns() == model.rows.columns();
            let prior = same.then_some(Prior {
                rows: Reuse { model: pm, next: pn, next_columns: next.map(|n| n.rows.columns()) == pn.map(|n| n.rows.columns()), rows: old },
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

    let has_caption = spec.caption.is_some() || (form == Form::Paired && (spec.left_header.is_some() || spec.right_header.is_some())) || form == Form::StackedPair;
    let caption_h = if has_caption { st.caption_height } else { 0.0 };
    let legend_entries: Vec<LegendEntry> = if matches!(form, Form::Shares | Form::Stacked) {
        cols.parts
            .iter()
            .map(|&c| {
                let column = &t.columns()[c];
                LegendEntry { label: column.label.to_string(), colour: column.paint.map_or(Color::TRANSPARENT, |p| p.resolve(cx.tokens)), hatched: false }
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
    let caption_top = body.y0 + st.pad_top;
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

    let next_rows = next.map(|n| (&n.rows, if n.rows.columns() == t.columns() { cols.clone() } else { Cols::of(&n.rows) }));
    let next_value = |i: usize, key: &RowKey, pick: fn(&Cols) -> Option<usize>| -> Option<f32> {
        let (nt, nc) = next_rows.as_ref()?;
        let j = match nt.rows().get(i) {
            Some(r) if r.key == *key => i,
            _ => nt.position(key)?,
        };
        magnitude(value_at(nt, j, pick(nc)))
    };

    let mut axes = Vec::new();
    let span_max = |pick: fn(&Cols) -> Option<usize>, abs: bool| -> Tween<f32> {
        if pick(&cols).is_none() && next_rows.as_ref().is_none_or(|(_, nc)| pick(nc).is_none()) {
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
    let caption = has_caption.then(|| Rect::new(body.x0, caption_top, body.x1, rows_top));
    let legend = (legend_h > 0.0).then(|| (Rect::new(body.x0, rows_bottom + axis_h, body.x1, rows_bottom + axis_h + legend_h), legend_entries));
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
            Taken::Head(p) => place(model, &cols, &next_rows, i, tops[i], &geo, &axes, bar_h, state, cx, Some(p)),
            Taken::Nothing => place(model, &cols, &next_rows, i, tops[i], &geo, &axes, bar_h, state, cx, None),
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
        let text = |c: Option<usize>| cell(t, i, c).text().and_then(TextValue::text).map(|x| x.as_str().to_owned());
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

#[expect(clippy::too_many_arguments, reason = "geometry reads every part of the body once and keeps the measured names")]
fn geometry(model: &BarsModel, cols: &Cols, shown: usize, body: Rect, w: f32, media: bool, cx: &Ctx<'_>, name_widths: &mut Vec<(TextValue, f32)>) -> Geo {
    let st: &BarsStyle = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let left = body.x0;
    let right = body.x1;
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
            g.name_w = if narrow { st.net_name_narrow } else { clamp(ratio(st.net_name_ratio), st.net_name_narrow, st.net_name_max) };
            g.readout_w = if narrow { st.net_readout_narrow } else { st.net_readout };
            g.pair_w = if g.show_pair { st.net_pair } else { 0.0 };
            g.pair_x = right - g.pair_w;
            g.readout_x = g.pair_x - if g.show_pair { st.net_gap } else { 0.0 } - g.readout_w;
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = (g.readout_x - st.net_gap).max(g.plot_left + st.min_plot);
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
        Form::Shares => {
            let narrow = w < st.share_narrow_below;
            g.show_readout = !narrow && any_readout;
            g.name_w = if narrow { st.share_name_narrow } else { clamp(ratio(st.share_name_ratio), st.share_name_min, st.share_name_max) };
            g.readout_w = if g.show_readout { st.share_readout } else { 0.0 };
            g.readout_x = right - g.readout_w;
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = (g.readout_x - if g.show_readout { st.name_gap } else { 0.0 }).max(g.plot_left + st.min_plot);
        }
        Form::Stacked => {
            let labels = cols.name.is_some_and(|c| (0..shown).any(|i| !matches!(t.cell(i, c), Cell::Empty)));
            g.show_readout = w >= st.stacked_readout_min_width && any_readout;
            g.name_w = if !labels {
                0.0
            } else if w < st.stacked_name_narrow_below {
                st.stacked_name_narrow
            } else {
                ratio(st.stacked_name_ratio).min(st.stacked_name_max)
            };
            g.readout_w = if g.show_readout { st.stacked_readout } else { 0.0 };
            g.readout_x = right - g.readout_w;
            g.plot_left = if g.name_w > 0.0 { name_x + g.name_w + st.name_gap } else { left };
            g.plot_right = (g.readout_x - if g.show_readout { st.name_gap } else { 0.0 }).max(g.plot_left + st.min_plot);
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
            g.name_w = if narrow { st.stacked_pair_name_narrow } else { clamp(ratio(st.stacked_pair_name_ratio), st.stacked_pair_name_min, st.stacked_pair_name_max) };
            g.show_readout = any_readout;
            g.readout_w = if g.show_readout { if narrow { st.stacked_pair_readout_narrow } else { st.stacked_pair_readout } } else { 0.0 };
            g.readout_x = right - g.readout_w;
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = (g.readout_x - if g.show_readout { st.net_gap } else { 0.0 }).max(g.plot_left + st.min_plot);
        }
        Form::Paired => {
            let narrow = w < st.paired_narrow_below;
            g.name_w = if narrow { st.paired_name_narrow } else { clamp(ratio(st.paired_name_ratio), st.paired_name_min, st.paired_name_max) };
            let gutter = if narrow { st.paired_gutter_narrow } else { st.paired_gutter };
            g.gutter_left = gutter;
            g.gutter_right = gutter;
            g.show_readout = !narrow && any_readout;
            g.readout_w = if g.show_readout { st.paired_readout } else { 0.0 };
            g.readout_x = right - g.readout_w;
            g.plot_left = name_x + g.name_w + st.name_gap;
            g.plot_right = (if g.show_readout { g.readout_x - st.paired_readout_gap } else { right }).max(g.plot_left + st.paired_min_plot);
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
        Form::Race => {
            let name_style = cx.ty(st.name_font);
            let mut widest: f32 = 0.0;
            if let Some(c) = cols.name {
                let mut longest: Vec<(usize, usize)> = (0..shown)
                    .filter_map(|i| t.cell(i, c).text().map(|text| (text.text().map_or(usize::MAX, |x| x.as_str().chars().count()), i)))
                    .collect();
                let sample = (st.name_sample_count as usize).min(longest.len());
                if sample < longest.len() {
                    longest.select_nth_unstable_by(sample, |a, b| b.cmp(a));
                }
                let earlier = std::mem::take(name_widths);
                for &(_, i) in &longest[..sample] {
                    if let Some(text) = t.cell(i, c).text() {
                        let width = earlier.iter().find(|(t, _)| t == text).map_or_else(|| cx.text.width(&name_of(text).drawn, &name_style), |(_, w)| *w);
                        name_widths.push((text.clone(), width));
                        widest = widest.max(width);
                    }
                }
            }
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
    g
}

struct Row<'a, 'b> {
    cx: &'a Ctx<'b>,
    height: f32,
    mid: f32,
    marks: Vec<Mark>,
    labels: Vec<Rect>,
    hits: Vec<(BarTarget, Option<usize>, Rect)>,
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
    next_rows: &Option<(&Table, Cols)>,
    i: usize,
    (top, height): (f32, f32),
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
    let mut r = Row { cx, height, mid, marks: Vec::new(), labels: Vec::new(), hits: Vec::new() };
    let band = Rect::new(g.left, 0.0, g.right, height);

    if is_section(t, cols, i) {
        let label = cell(t, i, cols.section).text().map(name_of).map(|f| f.drawn).unwrap_or_default();
        let text = cx.shape(&label, TypeRole::Label, Some(g.right - g.name_x));
        r.plain(g.left, text, cx.ink(ColourRole::TextSecondary));
        let ids = Ids::of(&key);
        let spoken = Spoken { name: label, printed: String::new(), spoken: String::new() };
        return Placed { index: i, key, top, height, marks: r.marks, labels: Vec::new(), hits: Vec::new(), spoken, section: true, axes: 0, head: 0, name_missing: false, ids, head_stamp: Stamp::fresh(), stamp: Stamp::fresh() };
    }

    let ink = cx.ink(ColourRole::TextPrimary);
    let muted = cx.ink(ColourRole::TextSecondary);
    let paint = cell(t, i, cols.paint).paint().unwrap_or(Paint::Role(ColourRole::DataMeasure));
    let colour = paint.resolve(cx.tokens);
    let (head_stamp, name_missing, spoken_name) = match earlier {
        Some(p) => {
            r.marks = p.marks;
            r.marks.truncate(p.head);
            (p.head_stamp, p.name_missing, p.spoken.name)
        }
        None => {
            let hovered = state.list.hover.as_ref().is_some_and(|h| h.row() == &key);
            let followed = spec.followed.as_ref() == Some(&key);
            let focused = state.list.keyboard && state.list.focus.as_ref().is_some_and(|f| f.row() == &key);
            if followed {
                r.marks.push(Mark::Band { rect: band, role: ColourRole::RowSelected });
            } else if hovered {
                r.marks.push(Mark::Band { rect: band, role: ColourRole::RowHover });
            }
            if focused {
                r.marks.push(Mark::Focus { rect: band });
            }
            if spec.form == Form::Net && i + 1 < t.len() {
                r.marks.push(Mark::Rule { rect: Rect::new(g.left, height - cx.hairline(), g.right, height), role: ColourRole::Hairline });
            }
            let who_name = cell(t, i, cols.name).text().map(name_of);
            let name_missing = who_name.as_ref().is_some_and(|n| n.look.is_missing());
            if let Some(rank) = cell(t, i, cols.rank).int() {
                let text = cx.shape(&rank.to_string(), st.rank_font, None);
                r.plain(g.rank_x + st.rank_width - text.width, text, cx.ink(st.rank_ink));
            }
            if let Some(a) = cell(t, i, cols.art).art() {
                let fr = Rect::from_size(g.media_x, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                r.marks.push(Mark::Art { rect: fr, art: a.clone() });
            }
            let spoken_name = match who_name {
                Some(f) => {
                    if g.name_w > 0.0 {
                        let whole = cx.shape(&f.drawn, st.name_font, None);
                        let shaped = if whole.width <= g.name_w { whole } else { cx.shape(&f.drawn, st.name_font, Some(g.name_w)) };
                        r.plain(g.name_x, shaped, if name_missing { muted } else { ink });
                    }
                    f.spoken
                }
                None => String::new(),
            };
            (Stamp::fresh(), name_missing, spoken_name)
        }
    };
    let head = r.marks.len();
    let bar_colour = if name_missing { cx.ink(ColourRole::Missing) } else { colour };
    let mut spoken = Spoken { name: spoken_name, printed: String::new(), spoken: String::new() };

    let fmt_of = |c: Option<usize>| c.map_or(Format::Integer, |c| t.columns()[c].format.clone());
    let next_of = |c: fn(&Cols) -> Option<usize>| -> Option<f32> {
        let (nt, nc) = next_rows.as_ref()?;
        let j = match nt.rows().get(i) {
            Some(r) if r.key == key => i,
            _ => nt.position(&key)?,
        };
        magnitude(value_at(nt, j, c(nc)))
    };
    let radius = cx.radius(st.bar_radius).min(bar_h * st.bar_radius_cap_ratio);
    let value_style = st.value_font;

    match spec.form {
        Form::Race => {
            let a = axes[0];
            let v = value_at(t, i, cols.value).cloned().unwrap_or_else(unrecorded);
            let f = formatted(&v, &fmt_of(cols.value));
            let readout_text = [cols.readout, cols.note, cols.shortfall]
                .iter()
                .filter_map(|&c| cell(t, i, c).text().and_then(TextValue::text).map(|x| x.as_str().to_owned()))
                .collect::<Vec<_>>()
                .join(" ");
            spoken.printed = f.drawn.clone();
            spoken.spoken = if readout_text.is_empty() { f.spoken.clone() } else { format!("{}, {readout_text}", f.spoken) };
            if f.look.is_missing() {
                r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), &f, false);
            } else {
                let now = magnitude(Some(&v)).unwrap_or(0.0).max(0.0);
                let later = next_of(|c| c.value).unwrap_or(now).max(0.0);
                let min = a.data(st.min_bar);
                let len = |x: f32| if x > 0.0 { x.max(min) } else { 0.0 };
                let by = r.bar_y(bar_h);
                let need = magnitude(value_at(t, i, cols.target)).filter(|n| *n > 0.0);
                let parts: Vec<(usize, f32)> = cols.parts.iter().filter_map(|&c| magnitude(value_at(t, i, Some(c))).map(|m| (c, m.max(0.0)))).collect();
                let unread = parts.len() < cols.parts.iter().filter(|&&c| value_at(t, i, Some(c)).is_some()).count();
                let next_part = |c: usize| -> Option<f32> {
                    let (nt, _) = next_rows.as_ref()?;
                    let j = nt.position(&key)?;
                    magnitude(nt.cell(j, nt.column(&t.columns()[c].key)?).value()).map(|m| m.max(0.0))
                };
                if (!parts.is_empty() || unread) && now > 0.0 && need.is_none() {
                    let gap = a.data(st.segment_gap);
                    let scale = Tween::new(len(now) / now, if later > 0.0 { len(later) / later } else { 0.0 });
                    let mut at = Tween::from(0.0);
                    let count = parts.len();
                    for (k, (c, m)) in parts.iter().enumerate() {
                        let m_later = next_part(*c).unwrap_or(*m);
                        let end = Tween::new(at.from + m * scale.from, at.to + m_later * scale.to);
                        let last = k + 1 == count;
                        let x1 = |e: f32| if last { e } else { (e - gap).max(0.0) };
                        let seg = Tween::new(Rect::new(at.from, by, x1(end.from), by + bar_h), Rect::new(at.to, by, x1(end.to), by + bar_h));
                        let pc = t.columns()[*c].paint.map_or(colour, |p| p.resolve(cx.tokens));
                        r.marks.push(Mark::Bar { axis: 0, rect: seg, colour: pc, corners: if last { Corners::ROUND_RIGHT } else { Corners::SQUARE }, radius });
                        at = end;
                    }
                    if (unread || v.reason().is_some()) && (at.from < len(now) || at.to < len(later)) {
                        let rest = Tween::new(Rect::new(at.from, by, len(now), by + bar_h), Rect::new(at.to, by, len(later).max(at.to), by + bar_h));
                        r.marks.push(Mark::Hatch { axis: Some(0), rect: rest });
                    }
                } else {
                    let rect = Tween::new(Rect::new(0.0, by, len(now), by + bar_h), Rect::new(0.0, by, len(later), by + bar_h));
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: bar_colour, corners: Corners::ROUND_RIGHT, radius });
                }
                let mut end = Tween::new(len(now), len(later));
                if let Some(n) = need {
                    let n_later = next_of(|c| c.target).unwrap_or(n);
                    if n > now {
                        let gap = Tween::new(Rect::new(len(now), by, n, by + bar_h), Rect::new(len(later), by, n_later.max(later), by + bar_h));
                        r.marks.push(Mark::Bar { axis: 0, rect: gap, colour: cx.ink(ColourRole::Negative).with_alpha(st.need_fill_opacity), corners: Corners::ROUND_RIGHT, radius });
                    }
                    r.marks.push(Mark::Tick {
                        axis: 0,
                        x: Tween::new(n, n_later),
                        y0: by - st.target_overhang,
                        y1: by + bar_h + st.target_overhang,
                        width: st.target_tick,
                        colour: ink,
                    });
                    end = Tween::new(end.from.max(n), end.to.max(n_later));
                }
                if g.show_readout && !readout_text.is_empty() {
                    readout(&mut r, t, cols, i, g, cx);
                    spoken.printed = readout_text;
                } else {
                    let text = cx.shape(&f.drawn, value_style, None);
                    let label_w = text.width;
                    let end_px = a.px(end.from);
                    let tab = if f.look == Look::Partial || f.look == Look::AtLeast { st.partial_tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
                    let outside = !g.value_inside && end_px + st.value_gap + label_w + tab <= g.right;
                    let lead = if f.look == Look::Zero { muted } else { ink };
                    if outside || end_px - g.plot_left < label_w + st.value_inside_pad + st.value_inside_pad {
                        let shifted = widget_core::ctx::shifted(text, st.value_gap);
                        let x0 = end_px + st.value_gap;
                        r.text(Some(0), end, shifted, lead, (x0, x0 + label_w));
                        if tab > 0.0 {
                            let tx = Tween::new(end.from + a.data(st.value_gap + label_w + st.partial_tab_gap), end.to + a.data(st.value_gap + label_w + st.partial_tab_gap));
                            let pr = Rect::from_size(0.0, (mid - f32::midpoint(cx.styles.table.partial_tab_h, 0.0)).round(), cx.styles.table.partial_tab_w, cx.styles.table.partial_tab_h);
                            r.marks.push(Mark::Hatch { axis: Some(0), rect: Tween::from(Rect::new(tx.from, pr.y0, tx.from + a.data(pr.width()), pr.y1)) });
                        }
                    } else {
                        let on = readable_on(bar_colour, cx.ink(ColourRole::TextOnAccent), ink);
                        let shifted = widget_core::ctx::shifted(text, -(label_w + st.value_inside_pad));
                        let x1 = end_px - st.value_inside_pad;
                        r.text(Some(0), end, shifted, on, (x1 - label_w, x1));
                    }
                }
            }
            r.hits.push((BarTarget::Row(key.clone()), None, band));
        }
        Form::Shares | Form::Stacked => {
            let whole = value_at(t, i, cols.whole).cloned().unwrap_or_else(unrecorded);
            let wf = formatted(&whole, &fmt_of(cols.whole));
            let by = r.bar_y(bar_h);
            let plot = Rect::new(g.plot_left, by, g.plot_right, by + bar_h);
            let mut printed = Vec::new();
            let mut said = Vec::new();
            if wf.look.is_missing() {
                said.push(wf.spoken.clone());
            }
            let measured_whole = whole.measured().is_some_and(|w| !w.is_zero());
            for &c in &cols.parts {
                let column = &t.columns()[c];
                let Some(pv) = value_at(t, i, Some(c)) else { continue };
                let pf = formatted(pv, &column.format);
                let share = (measured_whole && !pf.look.is_missing()).then(|| share_text(pv, &whole)).flatten();
                said.push(format!("{} {}", column.label, share.map_or(pf.spoken, |s| s.spoken)));
            }
            r.hits.push((BarTarget::Row(key.clone()), None, band));
            if wf.look.is_missing() || whole.measured().is_none_or(|w| w.is_zero()) {
                if wf.look.is_missing() {
                    r.marks.push(Mark::Hatch { axis: None, rect: Tween::from(plot) });
                    let words = cx.shape(&wf.drawn, TypeRole::Label, Some(plot.width()));
                    r.plain(plot.centre().x - f32::midpoint(words.width, 0.0), words, cx.ink(ColourRole::Missing));
                    printed.push(wf.drawn);
                } else {
                    r.marks.push(Mark::Bar { axis: 0, rect: Tween::from(Rect::new(0.0, by, 1.0, by + bar_h)), colour: cx.ink(ColourRole::BarTrack), corners: Corners::ROUND, radius });
                }
            } else {
                let a = axes[0];
                let gap = a.data(st.segment_gap);
                let wn = magnitude(Some(&whole)).unwrap_or(0.0);
                let next_whole = next_of(|c| c.whole).unwrap_or(wn);
                let mut at = Tween::from(0.0);
                let mut any_missing = false;
                let later_of = |c: usize, m: f32| next_rows.as_ref().and_then(|(nt, _)| magnitude(nt.cell(nt.position(&key)?, nt.column(&t.columns()[c].key)?).value())).unwrap_or(m);
                let amount = |c: usize| value_at(t, i, Some(c)).filter(|v| !formatted(v, &t.columns()[c].format).look.is_missing()).map(|v| magnitude(Some(v)).unwrap_or(0.0).max(0.0));
                let active: Vec<usize> = cols.parts.iter().copied().filter(|&c| amount(c).is_some_and(|m| m > 0.0 || later_of(c, m) > 0.0)).collect();
                for &c in &cols.parts {
                    let column = &t.columns()[c];
                    let Some(pv) = value_at(t, i, Some(c)) else { continue };
                    let pf = formatted(pv, &column.format);
                    if pf.look.is_missing() {
                        any_missing = true;
                        continue;
                    }
                    let m = magnitude(Some(pv)).unwrap_or(0.0).max(0.0);
                    let nm = later_of(c, m);
                    if m <= 0.0 && nm <= 0.0 {
                        continue;
                    }
                    let share_now = (m / wn).clamp(0.0, 1.0);
                    let share_later = if next_whole > 0.0 { (nm / next_whole).clamp(0.0, 1.0) } else { share_now };
                    let end = Tween::new((at.from + share_now).min(1.0), (at.to + share_later).min(1.0));
                    let last = active.last() == Some(&c) && !any_missing;
                    let x1 = |e: f32| if last { e } else { (e - gap).max(0.0) };
                    let rect = Tween::new(Rect::new(at.from, by, x1(end.from).max(at.from), by + bar_h), Rect::new(at.to, by, x1(end.to).max(at.to), by + bar_h));
                    let pc = column.paint.map_or(colour, |p| p.resolve(cx.tokens));
                    let first = active.first() == Some(&c);
                    let corners = match (first, last) {
                        (true, true) => Corners::ROUND,
                        (true, false) => Corners::ROUND_LEFT,
                        (false, true) => Corners::ROUND_RIGHT,
                        (false, false) => Corners::SQUARE,
                    };
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: pc, corners, radius });
                    let px = a.px(end.from) - a.px(at.from);
                    let shared = share_text(pv, &whole);
                    let share = shared.as_ref().map(|s| s.drawn.clone()).unwrap_or_default();
                    let full = format!("{} {share}", column.label);
                    if m > 0.0 {
                        printed.push(full.clone());
                    }
                    if px >= st.segment_label_min {
                        let label_ink = readable_on(pc, cx.ink(ColourRole::TextOnAccent), ink);
                        for candidate in [&full, &share] {
                            let shaped = cx.shape(candidate, TypeRole::Label, None);
                            if shaped.width <= px - st.segment_label_pad - st.segment_label_pad {
                                let w = shaped.width;
                                let centre = Tween::new(f32::midpoint(at.from, end.from), f32::midpoint(at.to, end.to));
                                let shifted = widget_core::ctx::shifted(shaped, -f32::midpoint(w, 0.0));
                                let cpx = a.px(centre.from);
                                let half = f32::midpoint(w, 0.0);
                                r.text(Some(0), centre, shifted, label_ink, (cpx - half, cpx + half));
                                break;
                            }
                        }
                    }
                    r.hits.push((BarTarget::Part(key.clone(), column.key.clone()), Some(0), Rect::new(at.from, 0.0, end.from, height)));
                    at = end;
                }
                if (any_missing || whole.reason().is_some()) && (at.from < 1.0 || at.to < 1.0) {
                    r.marks.push(Mark::Hatch { axis: Some(0), rect: Tween::new(Rect::new(at.from, by, 1.0, by + bar_h), Rect::new(at.to, by, 1.0, by + bar_h)) });
                }
            }
            if g.show_readout
                && let Some(text) = cell(t, i, cols.readout).text().and_then(TextValue::text)
            {
                let shaped = cx.shape(text.as_str(), TypeRole::Label, Some(g.readout_w));
                r.plain(g.readout_x + g.readout_w - shaped.width, shaped, muted);
            }
            spoken.printed = printed.join(", ");
            spoken.spoken = said.join(", ");
        }
        Form::Paired | Form::StackedPair => {
            let lv = value_at(t, i, cols.left).cloned().unwrap_or_else(unrecorded);
            let rv = value_at(t, i, cols.right).cloned().unwrap_or_else(unrecorded);
            let lf = formatted(&lv, &fmt_of(cols.left));
            let rf = formatted(&rv, &fmt_of(cols.right));
            let lname = cols.left.map(|c| t.columns()[c].label.to_string()).unwrap_or_default();
            let rname = cols.right.map(|c| t.columns()[c].label.to_string()).unwrap_or_default();
            spoken.printed = format!("{lname} {}, {rname} {}", lf.drawn, rf.drawn);
            spoken.spoken = format!("{lname} {}, {rname} {}", lf.spoken, rf.spoken);
            let l_now = magnitude(Some(&lv)).unwrap_or(0.0).max(0.0);
            let r_now = magnitude(Some(&rv)).unwrap_or(0.0).max(0.0);
            let l_later = next_of(|c| c.left).unwrap_or(l_now).max(0.0);
            let r_later = next_of(|c| c.right).unwrap_or(r_now).max(0.0);
            if spec.form == Form::Paired {
                let by = r.bar_y(bar_h);
                let left_fill = mix(bar_colour, cx.ink(ColourRole::GlassPanelFlat), st.left_tint_ratio);
                for (side, axis, f, now, later, fill) in [(Side::Left, 0usize, &lf, l_now, l_later, left_fill), (Side::Right, 1usize, &rf, r_now, r_later, bar_colour)] {
                    let a = axes[axis];
                    let right_side = side == Side::Right;
                    if f.look.is_missing() {
                        let slot = if right_side { Rect::new(g.centre + st.value_gap, 0.0, g.plot_right, height) } else { Rect::new(g.plot_left, 0.0, g.centre - st.value_gap, height) };
                        r.missing(slot, f, !right_side);
                    } else {
                        let min = a.data(st.min_bar);
                        let len = |x: f32| if x > 0.0 { x.max(min) } else { 0.0 };
                        if now > 0.0 || later > 0.0 {
                            let rect = Tween::new(Rect::new(0.0, by, len(now), by + bar_h), Rect::new(0.0, by, len(later), by + bar_h));
                            r.marks.push(Mark::Bar { axis, rect, colour: fill, corners: if right_side { Corners::ROUND_RIGHT } else { Corners::ROUND_LEFT }, radius });
                            if !right_side {
                                r.marks.push(Mark::Outline { axis, rect, colour: bar_colour, width: st.paired_outline, radius });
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
                            let tab = &cx.styles.table;
                            let past = |e: f32| e + a.data(st.value_gap + w + st.partial_tab_gap);
                            let y0 = (mid - f32::midpoint(tab.partial_tab_h, 0.0)).round();
                            let at = |e: f32| Rect::new(past(e), y0, past(e) + a.data(tab.partial_tab_w), y0 + tab.partial_tab_h);
                            r.marks.push(Mark::Hatch { axis: Some(axis), rect: Tween::new(at(end.from), at(end.to)) });
                        }
                    }
                }
                r.hits.push((BarTarget::Side(key.clone(), Side::Left), None, Rect::new(g.left, 0.0, g.centre, height)));
                r.hits.push((BarTarget::Side(key.clone(), Side::Right), None, Rect::new(g.centre, 0.0, g.right, height)));
            } else {
                let a = axes[0];
                let gap = st.stacked_pair_gap;
                let solid_y = (mid - bar_h - gap).round();
                let outline_y = (mid + gap).round();
                let min = a.data(st.min_bar);
                let len = |x: f32| if x > 0.0 { x.max(min) } else { 0.0 };
                if rf.look.is_missing() && lf.look.is_missing() {
                    r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), &rf, false);
                } else {
                    if rf.look.is_missing() {
                        r.marks.push(Mark::Hatch { axis: None, rect: Tween::from(Rect::from_size(g.plot_left, solid_y, cx.styles.table.partial_tab_h, bar_h)) });
                    } else if r_now > 0.0 || r_later > 0.0 {
                        r.marks.push(Mark::Bar { axis: 0, rect: Tween::new(Rect::new(0.0, solid_y, len(r_now), solid_y + bar_h), Rect::new(0.0, solid_y, len(r_later), solid_y + bar_h)), colour: bar_colour, corners: Corners::ROUND_RIGHT, radius });
                    }
                    if lf.look.is_missing() {
                        r.marks.push(Mark::Hatch { axis: None, rect: Tween::from(Rect::from_size(g.plot_left, outline_y, cx.styles.table.partial_tab_h, bar_h)) });
                    } else if l_now > 0.0 || l_later > 0.0 {
                        r.marks.push(Mark::Outline { axis: 0, rect: Tween::new(Rect::new(0.0, outline_y, len(l_now), outline_y + bar_h), Rect::new(0.0, outline_y, len(l_later), outline_y + bar_h)), colour: bar_colour, width: st.stacked_pair_outline, radius });
                    }
                }
                if g.show_readout
                    && let Some(text) = cell(t, i, cols.readout).text().and_then(TextValue::text)
                {
                    let shaped = cx.shape(text.as_str(), TypeRole::Data, Some(g.readout_w));
                    let x = g.readout_x + g.readout_w - shaped.width;
                    let w = shaped.width;
                    r.text(None, Tween::from(x.round()), shaped, ink, (x, x + w));
                }
                r.hits.push((BarTarget::Row(key.clone()), None, band));
            }
        }
        Form::Split => {
            let lv = value_at(t, i, cols.value).cloned();
            if let Some(lv) = &lv {
                let lf = formatted(lv, &fmt_of(cols.value));
                spoken.printed = lf.drawn.clone();
                spoken.spoken = lf.spoken.clone();
                if lf.look.is_missing() {
                    r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), &lf, true);
                } else {
                    let now = magnitude(Some(lv)).unwrap_or(0.0).max(0.0);
                    let later = next_of(|c| c.value).unwrap_or(now).max(0.0);
                    let by = r.bar_y(bar_h);
                    r.marks.push(Mark::Bar { axis: 0, rect: Tween::new(Rect::new(0.0, by, now, by + bar_h), Rect::new(0.0, by, later, by + bar_h)), colour: bar_colour, corners: Corners::ROUND_LEFT, radius });
                    let text = cx.shape(&lf.drawn, value_style, None);
                    let x1 = g.centre - st.split_value_inset;
                    let w = text.width;
                    r.text(None, Tween::from((x1 - w).round()), text, if lf.look == Look::Zero { muted } else { ink }, (x1 - w, x1));
                }
                r.hits.push((BarTarget::Row(key.clone()), None, Rect::new(g.left, 0.0, g.centre, height)));
            }
            if let Some(ov) = value_at(t, i, cols.opp_value).cloned() {
                let of = formatted(&ov, &fmt_of(cols.opp_value));
                let oname = cell(t, i, cols.opp_name).text().map(name_of);
                let opaint = cell(t, i, cols.opp_paint).paint().map_or(colour, |p| p.resolve(cx.tokens));
                if of.look.is_missing() {
                    r.missing(Rect::new(g.right_plot_left, 0.0, g.right_plot_right, height), &of, false);
                } else {
                    let now = magnitude(Some(&ov)).unwrap_or(0.0).max(0.0);
                    let later = next_of(|c| c.opp_value).unwrap_or(now).max(0.0);
                    let by = r.bar_y(bar_h);
                    r.marks.push(Mark::Bar { axis: 1, rect: Tween::new(Rect::new(0.0, by, now, by + bar_h), Rect::new(0.0, by, later, by + bar_h)), colour: opaint, corners: Corners::ROUND_RIGHT, radius });
                    let text = cx.shape(&of.drawn, value_style, None);
                    let x0 = g.centre + st.split_value_inset;
                    let w = text.width;
                    r.text(None, Tween::from(x0.round()), text, if of.look == Look::Zero { muted } else { ink }, (x0, x0 + w));
                }
                if let Some(n) = &oname {
                    let shaped = cx.shape(&n.drawn, st.name_font, Some(g.right_name_w));
                    r.plain(g.right_name_x + g.right_name_w - shaped.width, shaped, if n.look.is_missing() { muted } else { ink });
                }
                if let Some(a) = cell(t, i, cols.opp_art).art() {
                    let fr = Rect::from_size(g.right - g.media_w, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                    r.marks.push(Mark::Art { rect: fr, art: a.clone() });
                }
                let opp_spoken = format!("{}: {}", oname.as_ref().map(|n| n.spoken.clone()).unwrap_or_default(), of.spoken);
                let opp_printed = format!("{}: {}", oname.map(|n| n.drawn).unwrap_or_default(), of.drawn);
                spoken.printed = if spoken.printed.is_empty() { opp_printed } else { format!("{}, {opp_printed}", spoken.printed) };
                spoken.spoken = if spoken.spoken.is_empty() { opp_spoken } else { format!("{}, {opp_spoken}", spoken.spoken) };
                r.hits.push((BarTarget::Opponent(key.clone()), None, Rect::new(g.centre, 0.0, g.right, height)));
            }
        }
        Form::Net => {
            let a = axes[0];
            let v = value_at(t, i, cols.value).cloned().unwrap_or_else(unrecorded);
            let f = formatted(&v, &fmt_of(cols.value));
            spoken.printed = f.drawn.clone();
            spoken.spoken = f.spoken.clone();
            if f.look.is_missing() {
                r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), &f, false);
            } else {
                let now = magnitude(Some(&v)).unwrap_or(0.0);
                let later = next_of(|c| c.value).unwrap_or(now);
                let min = a.data(st.min_bar);
                let len = |x: f32| if x == 0.0 { 0.0 } else { x.signum() * x.abs().max(min) };
                let by = r.bar_y(bar_h);
                let negative = now < 0.0;
                let fill = if negative { cx.ink(ColourRole::Negative) } else { bar_colour };
                if now != 0.0 || later != 0.0 {
                    r.marks.push(Mark::Bar {
                        axis: 0,
                        rect: Tween::new(Rect::new(0.0, by, len(now), by + bar_h), Rect::new(0.0, by, len(later), by + bar_h)),
                        colour: fill,
                        corners: if negative { Corners::ROUND_LEFT } else { Corners::ROUND_RIGHT },
                        radius,
                    });
                }
            }
            let right_edge = g.readout_x + g.readout_w;
            if !f.look.is_missing() {
                let tone = match magnitude(Some(&v)) {
                    Some(n) if n < 0.0 => cx.ink(ColourRole::TextNegative),
                    Some(n) if n == 0.0 => muted,
                    _ => ink,
                };
                let text = cx.shape(&f.drawn, TypeRole::BodyStrong, Some(g.readout_w));
                let lift = if g.show_pair { -st.net_line_offset } else { 0.0 };
                let w = text.width;
                let x = (right_edge - w).round();
                r.label(None, Tween::from(x), lift, text, tone, (x, x + w));
                if g.show_pair
                    && let Some(caption) = cell(t, i, cols.caption).text().and_then(TextValue::text)
                {
                    let c = cx.shape(caption.as_str(), TypeRole::Label, Some(g.readout_w));
                    r.at(right_edge - c.width, st.net_line_offset, c, muted);
                }
            }
            if g.show_pair {
                for (column, dy) in [(cols.inflow, -st.net_line_offset), (cols.outflow, st.net_line_offset)] {
                    let Some(c) = column else { continue };
                    let label = t.columns()[c].label.to_string();
                    let lt = cx.shape(&label, TypeRole::Label, None);
                    r.at(g.pair_x, dy, lt, muted);
                    if let Some(pv) = t.cell(i, c).value() {
                        let pf = formatted(pv, &t.columns()[c].format);
                        let vt = cx.shape(&pf.drawn, TypeRole::Data, None);
                        r.at(g.pair_x + g.pair_w - vt.width, dy, vt, ink);
                    }
                }
            }
            r.hits.push((BarTarget::Row(key.clone()), None, band));
        }
    }
    let ids = Ids::of(&key);
    let axes = axes_of(&r.marks, &r.hits);
    Placed { index: i, key, top, height, marks: r.marks, labels: r.labels, hits: r.hits, spoken, section: false, axes, head, name_missing, ids, head_stamp, stamp: Stamp::fresh() }
}

fn readout(r: &mut Row<'_, '_>, t: &Table, cols: &Cols, i: usize, g: &Geo, cx: &Ctx<'_>) {
    let st = &cx.styles.bars;
    let text = |c: Option<usize>| cell(t, i, c).text().and_then(TextValue::text).map(|x| x.as_str().to_owned());
    let mut x = g.readout_x + g.readout_w;
    if let Some(s) = text(cols.shortfall) {
        let shaped = cx.shape(&s, TypeRole::BodyStrong, None);
        x -= shaped.width;
        r.plain(x, shaped, cx.ink(ColourRole::TextNegative));
        x -= st.readout_shortfall_gap;
    }
    if let Some(n) = text(cols.note) {
        let shaped = cx.shape(&n, TypeRole::Body, None);
        x -= shaped.width;
        r.plain(x, shaped, cx.ink(ColourRole::TextSecondary));
        x -= st.readout_part_gap;
    }
    if let Some(p) = text(cols.readout) {
        let shaped = cx.shape(&p, TypeRole::Data, Some((x - g.readout_x).max(0.0)));
        let w = shaped.width;
        r.text(None, Tween::from((x - w).round()), shaped, cx.ink(ColourRole::TextPrimary), (x - w, x));
    }
}
