use widget_core::Resolve;
use widget_core::hash::HashMap;
use std::sync::Arc;

use scene_marks::motion::{Decimal, nice_ceiling, ticks};
use scene_marks::{Color, Corners, Hatch, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::{BarsStyle, ColourRole, TypeRole};
use widget_core::ctx::{Ctx, FlagSet, baseline, readable_on};
use widget_core::fit::{label_beside, longest_indices};
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::{Cell, Paint, RowKey, Table};
use widget_core::series::{Dealt, SeriesColours};
use widget_core::legend_at::LegendAt;
use widget_core::paint::{LegendEntry, Pattern, legend_height, missing_stub, tick_labels};
use widget_core::value::Reason;
use widget_core::{Art, Fixed, Format, Formatted, ListState, Look, Previous, Rows, TextValue, Value};

use crate::facts::{Facts, Part, Said, Shape, compose, text_of, tween_to, tweens};
use widget_core::stamp::{at, row_stamp, unchanged};
use widget_core::{Fact, Share, Shown};
use crate::family::Bars;

use crate::model::{AxisChoice, BarsModel, BarsSpec, Form, Head, col};
use widget_models::bars::parts;
use crate::ratio::Ratio;
use widget_core::value::{Direction, compare_rows};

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
    Head(Head),
    Legend(Arc<str>),
    Caption,
}

impl BarTarget {
    pub fn row(&self) -> Option<&RowKey> {
        match self {
            BarTarget::Row(k) | BarTarget::Side(k, _) | BarTarget::Part(k, _) | BarTarget::Opponent(k, _) => Some(k),
            BarTarget::Head(_) | BarTarget::Legend(_) | BarTarget::Caption => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CaptionText {
    pub left: Option<ShapedText>,
    pub right: Option<ShapedText>,
    pub stacked: bool,
    pub cut: bool,
}

impl CaptionText {
    pub fn lines(&self) -> usize {
        if self.stacked { [&self.left, &self.right].into_iter().flatten().count() } else { 1 }
    }
}


const PAIRED: &str = "\u{203a}";
const PAIR_JOIN: &str = " \u{2192} ";

fn fitted(text: &str, role: TypeRole, width: f32, cx: &Ctx<'_>) -> ShapedText {
    cx.fit_words(text, role, width).unwrap_or_else(|| cx.fit_label(text, role, width))
}

pub fn caption_text(spec: &BarsSpec, width: f32, cx: &Ctx<'_>) -> CaptionText {
    let left = spec.caption.as_ref().map(|c| name_of(c).drawn).filter(|s| !s.is_empty());
    let right = spec.caption_right.as_deref().filter(|s| !s.is_empty());
    let whole = |text: &str, role| cx.shape(text, role, None);
    let (lw, rw) = (left.as_deref().map(|s| whole(s, TypeRole::Data)), right.map(|s| whole(s, TypeRole::Label)));
    let gap = cx.styles.bars.value_gap;
    let flag = if spec.caption_flag.is_some() { cx.styles.bars.flag_w + cx.styles.bars.flag_gap } else { 0.0 };
    let one_line = flag + lw.as_ref().map_or(0.0, |t| t.width) + rw.as_ref().map_or(0.0, |t| t.width) + if lw.is_some() && rw.is_some() { gap } else { 0.0 };
    if one_line <= width {
        return CaptionText { left: lw, right: rw, stacked: false, cut: false };
    }
    let left = left.as_deref().map(|s| fitted(s, TypeRole::Data, (width - flag).max(0.0), cx));
    let right = right.map(|s| fitted(s, TypeRole::Label, width, cx));
    let shortened = |fit: &Option<ShapedText>, whole: &Option<ShapedText>| fit.as_ref().zip(whole.as_ref()).is_some_and(|(fit, whole)| fit.width < whole.width);
    let cut = shortened(&left, &lw) || shortened(&right, &rw);
    CaptionText { stacked: left.is_some() && right.is_some(), left, right, cut }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarsState {
    pub list: ListState<BarTarget>,
    pub sort: Option<(Head, Direction)>,
    pub legend_open: bool,
    pub expanded: bool,
}

pub(crate) fn sorted_by(spec: &BarsSpec, state: &BarsState) -> Option<(Head, Direction)> {
    state.sort.or(spec.order.map(|h| (h, Direction::Descending))).filter(|_| spec.form == Form::Paired)
}

fn first_direction(head: Head) -> Direction {
    if head == Head::Name { Direction::Ascending } else { Direction::Descending }
}

pub fn sort_after_click(spec: &BarsSpec, state: &BarsState, head: Head) -> Option<(Head, Direction)> {
    let flip = |d: Direction| if d == Direction::Descending { Direction::Ascending } else { Direction::Descending };
    let next = match sorted_by(spec, state) {
        Some((h, d)) if h == head => (h, flip(d)),
        _ => (head, first_direction(head)),
    };
    (Some(next) != spec.order.map(|h| (h, Direction::Descending))).then_some(next)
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
    pub status: Option<usize>,
    pub parts: Vec<usize>,
    pub other: Vec<usize>,
    pub other_paint: Option<Paint>,
    pub every: Vec<usize>,
    pub head: Vec<usize>,
    pub series: Dealt<Arc<str>>,
    pub rows: Dealt<RowKey>,
    pub alike: Vec<Arc<str>>,
}

impl Cols {
    pub fn of(t: &Table) -> Self {
        let c = |k: &str| t.column(k);
        let parts: Vec<usize> = t.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(col::PART)).map(|(i, _)| i).collect();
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
            status: c(col::STATUS),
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
            every: parts.clone(),
            parts,
            other: Vec::new(),
            other_paint: None,
            series: Dealt::default(),
            rows: Dealt::default(),
            alike: Vec::new(),
            head: [col::RANK, col::ART, col::NAME, col::SECTION, col::COUNTRY].iter().filter_map(|k| c(k)).collect(),
        }
    }
}

impl Cols {
    fn fold(&mut self, t: &Table, rows: &[usize], named: &[Arc<str>], paint: Paint) {
        self.parts.clone_from(&self.every);
        self.other.clear();
        self.other_paint = None;
        if self.every.len() <= parts::SHOWN + 1 {
            return;
        }
        let kept = if named.is_empty() {
            parts::largest(t, rows.iter().copied(), &self.every)
        } else {
            named.iter().filter_map(|id| t.column(id)).collect()
        };
        let (parts, other): (Vec<usize>, Vec<usize>) = self.every.iter().partition(|c| kept.contains(c));
        self.parts = parts;
        self.other = other;
        self.other_paint = Some(paint);
    }

    fn deal(&mut self, t: &Table, (keyed, hatched): (bool, &[Arc<str>]), other: Paint, tokens: &scene_style::Tokens) {
        if !keyed {
            self.parts.clone_from(&self.every);
            self.other.clear();
            self.other_paint = None;
        }
        let column = |c: usize| &t.columns()[c];
        let painted = |c: &usize| column(*c).paint.map(|p| (column(*c).key.clone(), p));
        let (marked, solid): (Vec<usize>, Vec<usize>) = self.parts.iter().partition(|&&c| hatched.contains(&column(c).key));
        let mut book = SeriesColours::new(tokens);
        self.series = book.deal(solid.iter().filter_map(painted));
        let mut lone = Vec::new();
        for (key, paint) in marked.iter().filter_map(painted) {
            let twin = solid.iter().find(|&&c| column(c).paint == Some(paint)).map(|&c| &column(c).key);
            if !twin.is_some_and(|twin| self.series.follow(key.clone(), twin)) {
                lone.push((key, paint));
            }
        }
        self.series.extend(book.deal(lone));
        let (kept, folded): (Vec<usize>, Vec<usize>) = self.parts.iter().partition(|&&c| column(c).paint.is_none_or(|p| self.series.paint(&column(c).key, p).is_some()));
        if !folded.is_empty() {
            self.parts = kept;
            self.other.extend(folded);
            self.other.sort_unstable();
            self.other_paint = Some(other);
        }
        let mut kept: Vec<scene_style::Seen> = Vec::new();
        self.alike.clear();
        for &c in self.parts.iter().filter(|&&c| !hatched.contains(&column(c).key)) {
            let Some(paint) = self.part_paint(t, c) else { continue };
            let drawn = paint.resolve(tokens);
            let drawn = scene_style::Seen::of(scene_style::Srgb8::new(drawn.r(), drawn.g(), drawn.b()));
            if matches!(paint, Paint::Recorded(_)) && kept.iter().any(|k| !k.apart(drawn)) {
                self.alike.push(column(c).key.clone());
            } else {
                kept.push(drawn);
            }
        }
        let row = |i: usize| t.rows()[i].key.clone();
        let opp = |i: usize| cell(t, i, self.opp).key().cloned();
        let own = (0..t.len()).filter_map(|i| cell(t, i, self.paint).paint().map(|p| (row(i), p)));
        let theirs = (0..t.len()).filter_map(|i| opp(i).zip(cell(t, i, self.opp_paint).paint()));
        self.rows = SeriesColours::new(tokens).deal(own.chain(theirs).collect::<Vec<_>>());
    }

    pub fn part_paint(&self, t: &Table, c: usize) -> Option<Paint> {
        let column = &t.columns()[c];
        column.paint.and_then(|p| self.series.paint(&column.key, p))
    }

    pub fn part_pattern(&self, spec: &BarsSpec, key: &Arc<str>) -> Pattern {
        if spec.hatched.contains(key) {
            Pattern::Hatched
        } else if self.alike.contains(key) {
            Pattern::Striped
        } else {
            Pattern::Solid
        }
    }

    fn row_paint(&self, t: &Table, i: usize, opponent: bool, other: Paint) -> Option<Paint> {
        let (paint, key) = if opponent { (cell(t, i, self.opp_paint).paint()?, cell(t, i, self.opp).key()) } else { (cell(t, i, self.paint).paint()?, Some(&t.rows()[i].key)) };
        Some(key.map_or(Some(paint), |k| self.rows.paint(k, paint)).unwrap_or(other))
    }

    fn mapped(&self, from: &Table, to: &Table) -> Cols {
        let mut cols = Cols::of(to);
        cols.series = self.series.clone();
        cols.rows = self.rows.clone();
        cols.alike.clone_from(&self.alike);
        if self.other.is_empty() {
            return cols;
        }
        let kept: Vec<&Arc<str>> = self.parts.iter().map(|&c| &from.columns()[c].key).collect();
        let (parts, other): (Vec<usize>, Vec<usize>) = cols.every.iter().partition(|&&c| kept.contains(&&to.columns()[c].key));
        cols.parts = parts;
        cols.other = other;
        cols.other_paint = self.other_paint;
        cols
    }

    fn folds(&self) -> (&[usize], &[usize]) {
        (&self.parts, &self.other)
    }
}

fn part_total(t: &Table, rows: &[usize], c: usize) -> f64 {
    parts::total(t, rows.iter().copied(), c)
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

pub const NO_CELL: &str = "This figure was not recorded.";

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
    Focus { rect: Rect },
    Bar { axis: usize, rect: Tween<Rect>, colour: Color, corners: Corners, radius: f32, sign: Sign },
    Hatched { axis: usize, rect: Tween<Rect>, hatch: Hatch },
    Outline { axis: usize, rect: Tween<Rect>, colour: Color, width: f32, radius: f32, corners: Corners },
    Tick { axis: usize, x: Tween<f32>, y0: f32, y1: f32, width: f32, colour: Color },
    Text { axis: Option<usize>, origin: Tween<Point>, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art, alone: bool },
    Rule { rect: Rect, role: ColourRole },
    Shown { field: Field, shown: Shown },
    Own(Option<BarTarget>),
    From(Drill),
    Leaving,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drill {
    pub from: Rect,
    pub via: Rect,
    pub tint: scene_marks::Tint,
    pub out: bool,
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
    Ratio,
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
            Field::Ratio => "ratio".into(),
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
    pub slot: usize,
    pub last: bool,
    pub key: RowKey,
    pub top: f32,
    pub height: f32,
    pub held: bool,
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
    pub selected: Option<Rect>,
    pub lit: Option<Rect>,
    pub said: widget_core::tooltip::Seen,
    pub printed: widget_core::tooltip::Seen,
}

impl PartialEq for Placed {
    fn eq(&self, o: &Self) -> bool {
        (self.index, self.slot, self.last, &self.key, self.top, self.height, self.section, self.axes, self.head, self.name_missing, &self.art, &self.opp_art)
            == (o.index, o.slot, o.last, &o.key, o.top, o.height, o.section, o.axes, o.head, o.name_missing, &o.art, &o.opp_art)
            && self.held == o.held
            && self.marks == o.marks
            && self.labels == o.labels
            && self.areas == o.areas
            && self.entering == o.entering
            && self.spoken == o.spoken
            && self.ids == o.ids
            && self.selected == o.selected
            && self.lit == o.lit
    }
}

impl Mark {
    pub fn axis(&self) -> Option<usize> {
        match self {
            Mark::Bar { axis, .. } | Mark::Hatched { axis, .. } | Mark::Outline { axis, .. } | Mark::Tick { axis, .. } | Mark::Text { axis: Some(axis), .. } => Some(*axis),
            _ => None,
        }
    }
}

fn axes_of(marks: &[Mark]) -> u32 {
    marks.iter().filter_map(Mark::axis).fold(0, |used, axis| used | 1 << axis)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Geo {
    pub share_detail: bool,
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
    pub short: bool,
    pub ranked: bool,
    pub gap: f32,
    pub names: FlagSet,
    pub held: f32,
    pub tips: bool,
    pub forms: Vec<(Format, widget_core::format::Shared)>,
}

impl Geo {
    pub fn figure(&self, v: &Value, format: &Format) -> Formatted {
        let full = formatted(v, format);
        let form = self.forms.iter().find(|(f, _)| f == format).map(|(_, form)| form);
        let figure = v.measured().or_else(|| v.is_zero().then_some(Fixed::ZERO)).filter(|n| !full.look.is_missing() && widget_core::format::format_shown(*n, format).is_ok_and(|shown| shown == full.drawn));
        match (form, figure) {
            (Some(form), Some(n)) => widget_core::format::format_shared(n, format, form).map_or_else(|_| shown_value(v, format, self.short), |drawn| Formatted { drawn, ..full }),
            _ => shown_value(v, format, self.short),
        }
    }
}

fn column_forms(t: &Table, cols: &Cols, rows: &[usize], short: bool) -> Vec<(Format, widget_core::format::Shared)> {
    let figured = [cols.value, cols.whole, cols.left, cols.right, cols.opp_value, cols.inflow, cols.outflow].into_iter().flatten();
    let mut sets: Vec<(Format, Vec<Fixed>)> = Vec::new();
    for c in figured {
        let format = &t.columns()[c].format;
        let values = rows.iter().filter_map(|&i| t.cell(i, c).value()).filter_map(|v| v.measured().or_else(|| v.is_zero().then_some(Fixed::ZERO)));
        match sets.iter_mut().find(|(f, _)| f == format) {
            Some((_, held)) => held.extend(values),
            None => sets.push((format.clone(), values.collect())),
        }
    }
    sets.into_iter()
        .filter_map(|(format, values)| {
            let forms = widget_core::format::set_forms(&values, &format);
            let shown = values.iter().filter_map(|v| widget_core::format::shown_decimals(*v, &format)).max().unwrap_or(0);
            let within = |form: &&widget_core::format::Shared| values.iter().filter_map(|v| widget_core::format::shared_decimals(*v, &format, form)).all(|d| d <= shown);
            let form = if short { forms.iter().find(|f| f.compacted()) } else { forms.iter().filter(|f| !f.compacted()).find(within) };
            form.copied().map(|form| (format, form))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadPlace {
    pub head: Option<Head>,
    pub text: Option<ShapedText>,
    pub x: f32,
    pub swatch: Option<(Rect, Color)>,
    pub arrow: Option<(f32, Direction)>,
    pub cue: Option<(f32, Direction)>,
    pub ink: Color,
    pub rect: Rect,
    pub name: String,
    pub whole: bool,
}

pub fn foot(model: &BarsModel) -> widget_core::frame::Foot {
    foot_drawing(model, None, false)
}

pub(crate) fn foot_drawing(model: &BarsModel, grown: Option<u32>, axis_unit: bool) -> widget_core::frame::Foot {
    let spec = &model.spec.0;
    if model.rows.is_empty() {
        return widget_core::frame::Foot::total(spec.total.clone());
    }
    let headed = match spec.form {
        Form::Paired => spec.left_header.is_some() || spec.right_header.is_some() || spec.name_header.is_some(),
        Form::Net => spec.name_header.is_some() || spec.bar_header.is_some(),
        _ => false,
    };
    let unit = spec.unit.as_deref().filter(|_| spec.total.is_none());
    let t = &model.rows;
    let cols = Cols::of(t);
    let known = spec.counted.or_else(|| spec.top.map(|top| (top, u32::try_from((0..t.len()).filter(|&i| !is_section(t, &cols, i)).count()).unwrap_or(u32::MAX)))).map(|(top, of)| (grown.unwrap_or(top), of));
    let (top, rows) = known.map_or((None, 0), |(top, of)| (Some(top), of as usize));
    let countries = (0..t.len()).any(|i| !matches!(cell(t, i, cols.country), Cell::Empty) || cell(t, i, cols.art).art().is_some_and(Art::is_flag));
    use widget_core::frame::{COUNTRIES, Count, Phrase};
    let count = || Phrase::Count(Count::new(rows, top, COUNTRIES, false));
    let counted = (matches!(spec.form, Form::Race | Form::Shares | Form::Stacked | Form::Split) && countries && known.is_some()).then(count);
    let ranked = known.filter(|_| countries).map(|_| count());
    let ranked_by = |by: &str| ranked.iter().cloned().chain([Phrase::ranked(None, by)]).collect::<Vec<_>>();
    let all = (matches!(spec.form, Form::Race | Form::Shares) && counted.is_some() && top.is_some_and(|top| (top as usize) < rows)).then_some(rows);
    let scope: Option<Vec<Phrase>> = match spec.form {
        _ if headed => (!spec.foot.is_empty())
            .then(|| match (spec.counted.map(|(chosen, _)| chosen).or(spec.top), grown) {
                (Some(chosen), Some(drawn)) => spec.foot.iter().map(|phrase| phrase.shown_top(chosen, drawn)).collect(),
                _ => spec.foot.clone(),
            })
            .or_else(|| known.and(spec.left_header.as_deref()).map(ranked_by)),
        Form::Shares if !spec.counts => match (counted, spec.unit.as_deref()) {
            (counted, Some(unit)) => Some(counted.into_iter().chain([Phrase::ShareOf(unit.into())]).collect()),
            (counted, None) => counted.map(|counted| vec![counted]),
        },
        Form::Race | Form::Shares | Form::Stacked | Form::Split if counted.is_some() => counted.map(|counted| [counted].into_iter().chain(unit.map(|unit| Phrase::ranked(None, unit))).collect()),
        Form::Race if axis_unit => None,
        Form::Shares | Form::Stacked | Form::Race | Form::Split => unit.map(|unit| vec![Phrase::said(unit)]),
        _ if spec.tracks => unit.map(|unit| vec![Phrase::said(unit)]),
        _ => None,
    };
    widget_core::frame::Foot { scope: scope.map(widget_core::frame::Scope::of), total: spec.total.clone(), all, share: None }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AxisTicks {
    pub top: f32,
    pub height: f32,
    pub ticks: Vec<(Decimal, ShapedText)>,
    pub every: usize,
}

fn label_every(ticks: &[(Decimal, ShapedText)], a: &AxisPlace, gap: f32) -> usize {
    let n = ticks.len();
    let [(first, _), (second, _), ..] = ticks else { return 1 };
    let spacing = ((second.to_f64() - first.to_f64()) as f32) * a.scale();
    let widest = ticks.iter().map(|(_, t)| t.width).fold(0.0f32, f32::max) + gap;
    let fits = |k: usize| spacing * k as f32 >= widest;
    (1..n).find(|&k| fits(k) && (n - 1) % k == 0).or_else(|| (1..n).find(|&k| fits(k))).unwrap_or(n.max(1))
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
    pub drawn: Vec<usize>,
    pub shown: usize,
    pub grown: Option<u32>,
    pub rows_top: f32,
    pub viewport: f32,
    pub window: f32,
    pub extent: f32,
    pub scroll: f32,
    pub axes: Vec<AxisPlace>,
    pub ticks: Option<AxisTicks>,
    pub axis_unit: Option<(f32, ShapedText)>,
    pub caption: Option<Rect>,
    pub caption_text: Option<CaptionText>,
    pub legend: Option<(Rect, Vec<LegendEntry>)>,
    pub legend_at: LegendAt,
    pub legend_note: Option<Rect>,
    pub legend_stops: Vec<(BarTarget, Rect)>,
    pub heads: Vec<HeadPlace>,
    pub head_rect: Option<Rect>,
    pub order: Vec<usize>,
    pub slots: Vec<usize>,
    pub visible: Vec<Placed>,
    pub kept: Option<(usize, usize, f32)>,
    pub chrome: Stamp,
    spare: Vec<Placed>,
    name_widths: Vec<(TextValue, f32)>,
    pub natural: widget_core::natural::Natural,
}

impl BarsLayout {
    pub fn row_rect(&self, i: usize) -> Rect {
        let (top, h) = self.visible.iter().find(|p| p.slot == i).map_or_else(|| self.tops.get(i).copied().unwrap_or_default(), |p| (p.top, p.height));
        let y = self.rows_top + top - self.scroll;
        Rect::new(self.body.x0, y, self.body.x1, y + h)
    }

    pub fn index_of(&self, model: &BarsModel, key: &RowKey) -> Option<usize> {
        let row = model.rows.position(key)?;
        let at = self.drawn.iter().position(|&i| i == row)?;
        Some(self.slots.get(at).copied().unwrap_or(at))
    }

    pub(crate) fn model_row(&self, slot: usize) -> usize {
        let at = self.order.get(slot).copied().unwrap_or(slot);
        self.drawn.get(at).copied().unwrap_or(at)
    }

    pub fn rows_end(&self) -> f32 {
        self.rows_top + self.window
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
        let index = self.layout.model_row(index);
        let key = t.rows()[index].key.clone();
        let left = !matches!(cell(t, index, c.value), Cell::Empty);
        if self.layout.form == Form::Split && !left && !matches!(cell(t, index, c.opp_value), Cell::Empty) {
            BarTarget::Opponent(key, cell(t, index, c.opp).key().cloned())
        } else {
            BarTarget::Row(key)
        }
    }

    fn position(&self, target: &BarTarget) -> Option<usize> {
        if let BarTarget::Head(h) = target {
            return self.layout.heads.iter().any(|p| p.head == Some(*h)).then_some(0);
        }
        if let BarTarget::Legend(id) = target {
            return self.layout.legend.as_ref().is_some_and(|(_, entries)| entries.iter().any(|e| e.id.as_ref() == Some(id))).then_some(0);
        }
        if *target == BarTarget::Caption {
            return self.layout.caption_text.as_ref().is_some_and(|c| c.cut).then_some(0);
        }
        let slot = self.layout.index_of(self.model, target.row()?)?;
        let i = self.layout.model_row(slot);
        let (t, c, form) = (&self.model.rows, &self.layout.cols, self.layout.form);
        let held = |col: Option<usize>| !matches!(cell(t, i, col), Cell::Empty);
        let valid = !is_section(t, c, i)
            && match target {
                BarTarget::Row(_) => form != Form::Split || held(c.value),
                BarTarget::Part(_, part) => {
                    matches!(form, Form::Shares | Form::Stacked | Form::Race)
                        && (c.parts.iter().any(|&p| *t.columns()[p].key == **part)
                            || (!c.other.is_empty() && **part == *crate::facts::OTHER_PART)
                            || self.layout.placed(&t.rows()[i].key).is_some_and(|p| p.entering.iter().any(|(k, _)| k == part)))
                }
                BarTarget::Side(..) => form == Form::Paired,
                BarTarget::Opponent(_, opp) => form == Form::Split && held(c.opp_value) && cell(t, i, c.opp).key() == opp.as_ref(),
                BarTarget::Head(_) | BarTarget::Legend(_) | BarTarget::Caption => false,
            };
        valid.then_some(slot)
    }

    fn is_heading(&self, index: usize) -> bool {
        is_section(&self.model.rows, &self.layout.cols, self.layout.model_row(index))
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.tops.get(index).copied().unwrap_or_default()
    }

    fn name(&self, index: usize) -> &str {
        cell(&self.model.rows, self.layout.model_row(index), self.layout.cols.name).text().and_then(TextValue::text).map_or("", |t| t.as_str())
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

pub(crate) fn drawn_rows(t: &Table, cols: &Cols, top: Option<u32>, followed: Option<&RowKey>) -> Vec<usize> {
    let n = shown_rows(t, cols, top);
    let mut rows: Vec<usize> = (0..n).collect();
    if let Some(f) = followed.and_then(|key| t.position(key)).filter(|&f| f >= n && !is_section(t, cols, f)) {
        rows.extend((n..f).rfind(|&i| is_section(t, cols, i)));
        rows.push(f);
    }
    rows
}

fn data_rows(t: &Table, cols: &Cols) -> usize {
    (0..t.len()).filter(|&i| !is_section(t, cols, i)).count()
}

fn shown_rows(t: &Table, cols: &Cols, top: Option<u32>) -> usize {
    let Some(top) = top else { return t.len() };
    let (mut data, mut n) = (0usize, 0usize);
    for i in 0..t.len() {
        if !is_section(t, cols, i) {
            data += 1;
            if data > top as usize {
                break;
            }
            n = i + 1;
        }
    }
    n
}

fn is_section(t: &Table, cols: &Cols, row: usize) -> bool {
    !matches!(cell(t, row, cols.section), Cell::Empty)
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
    fn take(&mut self, t: &Table, cols: &Cols, next: Option<&BarsModel>, (i, slot, last): (usize, usize, bool), (top, height): (f32, f32)) -> Taken {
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
        let shaped = p.height == height && p.last == last && crate::facts::tied(&self.model.rows, cols, p.index) == crate::facts::tied(t, cols, i);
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
        p.slot = slot;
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
    caption_text: Option<CaptionText>,
    legend: Option<(Rect, Vec<LegendEntry>)>,
    heads: Vec<HeadPlace>,
    chrome: Stamp,
    row_height: f32,
    bar_height: f32,
    rows_top: f32,
    viewport: f32,
    window: f32,
    extent: f32,
    drawn: Vec<usize>,
    name_widths: Vec<(TextValue, f32)>,
}

fn same_geometry_inputs((pm, was): (&Table, &[usize]), (t, drawn): (&Table, &[usize]), cols: &Cols) -> bool {
    let picks = [cols.name, cols.short, cols.country, cols.art, cols.opp_name, cols.opp_art, cols.readout, cols.note, cols.shortfall, cols.inflow, cols.left, cols.right];
    let same = |a: Option<&Cell>, b: Option<&Cell>| match (a, b) {
        (Some(a), Some(b)) => a.same_storage(b),
        (None, None) => true,
        _ => false,
    };
    was.len() == drawn.len()
        && drawn.iter().zip(was).all(|(&i, &j)| {
            let (a, b) = (&t.rows()[i], &pm.rows()[j]);
            std::sync::Arc::ptr_eq(&a.key.0, &b.key.0) && picks.iter().flatten().all(|&c| same(a.cells.get(c), b.cells.get(c)))
        })
}

fn scale_of(a: &AxisPlace) -> (f32, f32, f32, f32) {
    (a.origin, a.sign, a.target, a.scale())
}

#[derive(Clone, Copy)]
struct Span0 {
    rect: Rect,
    origin: f32,
    per_unit: f32,
    colour: Color,
    gone: bool,
    drill: Option<Drill>,
}

type Spans = HashMap<(RowKey, Arc<str>), Span0>;

#[derive(Default)]
struct Before {
    spans: Spans,
    into: Option<Arc<str>>,
    out_of: Option<Arc<str>>,
}

fn before_of(previous: &Previous<'_, Bars>, model: &BarsModel) -> Before {
    let spans = spans_of(&previous.layout, std::ptr::eq(previous.model, model));
    let (Some(was), Some(is)) = (previous.model.spec.0.drill.as_ref(), model.spec.0.drill.as_ref()) else { return Before { spans, ..Before::default() } };
    let step = |from: &widget_core::Drillable, to: &widget_core::Drillable| to.trail.last().and_then(|last| from.parts.iter().find(|(_, into)| into.ids == last.ids)).map(|(key, _)| Arc::clone(key));
    Before { spans, into: step(was, is), out_of: step(is, was) }
}

fn names(part: &str, drill_key: Option<&Arc<str>>) -> bool {
    drill_key.is_some_and(|d| part == &**d || part.strip_prefix(crate::model::col::PART) == Some(&**d))
}
type Drawn = (Arc<str>, Rect, Color);

fn spans_of(l: &BarsLayout, same_model: bool) -> Spans {
    let mut out = HashMap::default();
    let (origin, per_unit) = l.axes.first().map_or((0.0, 1.0), |a| (a.origin, a.sign * a.scale()));
    for p in &l.visible {
        let mut owner: Option<(&Arc<str>, bool, Option<Drill>)> = None;
        for m in &p.marks {
            let (rect, colour) = match m {
                Mark::Own(Some(BarTarget::Part(_, part))) => {
                    owner = Some((part, false, None));
                    continue;
                }
                Mark::Own(_) => {
                    owner = None;
                    continue;
                }
                Mark::Leaving => {
                    owner = owner.map(|(part, _, d)| (part, true, d));
                    continue;
                }
                Mark::From(d) => {
                    owner = owner.map(|(part, gone, _)| (part, gone, Some(*d).filter(|_| same_model)));
                    continue;
                }
                Mark::Bar { axis: 0, rect, colour, .. } => (rect, *colour),
                Mark::Hatched { axis: 0, rect, hatch } => (rect, hatch.line),
                _ => continue,
            };
            if let Some((part, gone, drill)) = owner {
                out.insert((p.key.clone(), Arc::clone(part)), Span0 { rect: rect.from, origin, per_unit, colour, gone, drill });
            }
        }
    }
    out
}

fn under(part: &str, of: &str) -> bool {
    part.len() > of.len() && part.starts_with(of) && part.as_bytes()[of.len()] == b'/'
}

fn union(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects.reduce(|a, b| Rect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1)))
}

type Gone = (Arc<str>, Rect, Option<Drill>, Color);

fn drills(before: &Before, row: &RowKey, now: &[Drawn], origin: f32) -> (HashMap<Arc<str>, Drill>, Vec<Gone>) {
    let mut drills = HashMap::default();
    let Some(whole) = union(now.iter().map(|d| d.1)) else { return (drills, Vec::new()) };
    let here = |r: Rect, s: &Span0| {
        let (a, b) = match s.per_unit {
            0.0 => (s.origin, s.origin),
            _ if s.origin == origin => (r.x0, r.x1),
            per_unit => {
                let shift = (s.origin - origin) / per_unit;
                (r.x0 + shift, r.x1 + shift)
            }
        };
        Rect::new(a.min(b), r.y0, a.max(b), r.y1)
    };
    let all: Vec<(&Arc<str>, Span0)> = before
        .spans
        .iter()
        .filter(|((r, _), _)| r == row)
        .map(|((_, k), s)| (k, Span0 { rect: here(s.rect, s), drill: s.drill.map(|d| Drill { from: here(d.from, s), via: here(d.via, s), ..d }), ..*s }))
        .collect();
    let old: Vec<(&Arc<str>, Span0)> = all.iter().copied().filter(|(_, s)| !s.gone).collect();
    let had = |k: &str| old.iter().any(|(o, _)| ***o == *k);
    let edge = |rect: Rect, right: bool| {
        let x = if right { whole.x1 } else { whole.x0 };
        Rect::new(x, rect.y0, x, rect.y1)
    };
    let (mut widened, mut closed) = (None, None);
    for (at, (part, _, colour)) in now.iter().enumerate() {
        if let Some((_, s)) = old.iter().find(|(o, _)| **o == *part) {
            if let Some(d) = s.drill {
                drills.insert(part.clone(), d);
            }
            continue;
        }
        let parent = old.iter().filter(|(o, _)| under(part, o)).max_by_key(|(o, _)| o.len()).or_else(|| old.iter().find(|(o, _)| names(o, before.into.as_ref())));
        let closing = names(part, before.out_of.as_ref());
        let below = |o: &str| under(o, part) || closing && !now.iter().any(|(n, _, _)| **n == *o);
        if let Some((_, a)) = parent {
            drills.insert(part.clone(), Drill { from: a.rect, via: whole, tint: a.colour.tint_over(*colour), out: false });
            widened = widened.or(Some(a.rect));
        } else if let Some(r) = union(old.iter().filter(|(o, _)| below(o)).map(|(_, s)| s.rect)) {
            let widest = old.iter().filter(|(o, _)| below(o)).max_by(|a, b| a.1.rect.width().total_cmp(&b.1.rect.width())).map_or(*colour, |(_, s)| s.colour);
            drills.insert(part.clone(), Drill { from: r, via: r, tint: widest.tint_over(*colour), out: true });
            closed = closed.or(Some(at));
        }
    }
    if let Some(p) = closed {
        for (at, (part, rect, _)) in now.iter().enumerate() {
            if !had(part) && !drills.contains_key(part) {
                let z = edge(*rect, at > p);
                drills.insert(part.clone(), Drill { from: z, via: z, tint: scene_marks::UNTINTED, out: true });
            }
        }
    }
    let kept = |o: &str| names(o, before.into.as_ref()) || now.iter().any(|(n, _, _)| **n == *o || under(n, o) || under(o, n));
    let mut leaving: Vec<Gone> = all.iter().filter(|(o, s)| s.gone && !now.iter().any(|(n, _, _)| n == *o)).map(|(o, s)| (Arc::clone(o), s.rect, s.drill, s.colour)).collect();
    if let Some(w) = widened {
        leaving.extend(old.iter().filter(|(o, _)| !kept(o)).map(|(o, s)| {
            let squeezed = edge(s.rect, s.rect.x0 >= w.x1);
            (Arc::clone(o), squeezed, Some(Drill { from: s.rect, via: squeezed, tint: scene_marks::UNTINTED, out: false }), s.colour)
        }));
    }
    leaving.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
    (drills, leaving)
}

fn leave(r: &mut Row<'_, '_>, row: &RowKey, leaving: Vec<Gone>, radius: f32) {
    for (part, rect, drill, colour) in leaving {
        r.marks.push(Mark::Own(Some(BarTarget::Part(row.clone(), part))));
        r.marks.push(Mark::Leaving);
        r.marks.extend(drill.map(Mark::From));
        r.marks.push(Mark::Bar { axis: 0, rect: Tween::from(rect), colour, corners: Corners::SQUARE, radius, sign: Sign::Any });
        r.marks.push(Mark::Own(None));
    }
}

pub fn layout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, Bars>>) -> BarsLayout {
    let before = previous.as_ref().map(|p| before_of(p, model)).unwrap_or_default();
    let next = tween_to(model, next);
    let frame = |n: Option<&BarsModel>| n.map(|n| (n.spec.clone(), n.rows.columns().to_vec()));
    let (mut tops, mut visible, mut prior) = match previous {
        Some(Previous { model: pm, next: pn, state: ps, body: pb, layout: pl }) => {
            let BarsLayout { mut tops, visible: mut old, spare: mut fresh, geo, axes, ticks, caption, caption_text, legend, heads, chrome, row_height, bar_height, cols, rows_top, viewport, window, extent, drawn, name_widths, .. } = pl;
            tops.clear();
            fresh.clear();
            old.reverse();
            let same = pb == body && ps.expanded == state.expanded && ps.sort == state.sort && ps.legend_open == state.legend_open && ps.list.same_but_scroll(&state.list) && pm.spec == model.spec && pm.rows.columns() == model.rows.columns();
            let prior = same.then_some(Prior {
                rows: Reuse { model: pm, next: tween_to(pm, pn), next_frame: frame(next) == frame(tween_to(pm, pn)), rows: old },
                cols,
                geo,
                axes,
                ticks,
                caption,
                caption_text,
                legend,
                heads,
                chrome,
                row_height,
                bar_height,
                rows_top,
                viewport,
                window,
                extent,
                drawn,
                name_widths,
            });
            (tops, fresh, prior)
        }
        None => (Vec::new(), Vec::new(), None),
    };
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let (mut cols, was) = match &mut prior {
        Some(p) => {
            let cols = std::mem::take(&mut p.cols);
            let was = (cols.parts.clone(), cols.other.clone(), (cols.series.clone(), cols.rows.clone()));
            (cols, Some(was))
        }
        None => (Cols::of(t), None),
    };
    let form = spec.form;
    let pad2 = st.pad_x + st.pad_x;
    let w = body.width() + pad2;
    let h = body.height();

    let followed = spec.followed.as_ref();
    let mut drawn = drawn_rows(t, &cols, spec.top, followed);
    let keyed_race = form == Form::Race && !cols.every.is_empty() && spec.unsplit.is_none() && !spec.own_parts;
    let keyed_parts = matches!(form, Form::Shares | Form::Stacked) && !spec.own_parts || keyed_race;
    let keyed = keyed_parts || form == Form::StackedPair || spec.pair_legend.is_some();
    let legend_at = if keyed { spec.legend.shown(widget_core::paint::wide(body, cx)) } else { LegendAt::Top };
    let side = keyed && legend_at == LegendAt::Side;
    let on_top = keyed && legend_at != LegendAt::Bottom;
    let side_gap = cx.styles.legend.entry_gap + if spec.drill.is_some() { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
    if keyed_parts {
        cols.fold(t, &drawn, &spec.named_parts, Paint::Role(st.other_part_mark));
    }
    cols.deal(t, (keyed_parts, &spec.hatched), Paint::Role(st.other_part_mark), cx.tokens);
    let same_fold = was.as_ref().is_none_or(|(parts, other, dealt)| cols.folds() == (parts.as_slice(), other.as_slice()) && (&cols.series, &cols.rows) == (&dealt.0, &dealt.1));
    let legend_entries: Vec<LegendEntry> = if let Some(pair) = spec.pair_legend {
        pair.into_iter().zip([Pattern::Solid, Pattern::Outlined]).map(|((id, label), pattern)| {
            let entry = LegendEntry::new(label, cx.ink(st.primary_ink)).toggles(Arc::from(id), &spec.hidden);
            let pattern = if form == Form::Race && !entry.hidden { Pattern::Solid } else { pattern };
            LegendEntry { pattern, ..entry }
        }).collect()
    } else if form == Form::StackedPair {
        [(&spec.right_header, Pattern::Solid), (&spec.left_header, Pattern::Outlined)]
            .into_iter()
            .filter_map(|(label, pattern)| Some(LegendEntry { pattern, ..LegendEntry::new(label.as_deref()?, cx.ink(st.primary_ink)) }))
            .collect()
    } else if keyed_parts {
        let other_size = cols.other.iter().map(|&c| part_total(t, &drawn, c)).sum();
        let other = cols.other_paint.filter(|_| !cols.other.is_empty()).map(|p| LegendEntry::new(crate::facts::OTHER, p.resolve(cx.tokens)).toggles(Arc::from(widget_core::legend_toggle::OTHER_ID), &spec.hidden).sized(Some(other_size)));
        cols.parts
            .iter()
            .map(|&c| {
                let column = &t.columns()[c];
                let colour = cols.part_paint(t, c).map_or(cx.ink(st.missing_mark), |p| p.resolve(cx.tokens));
                let art = spec.part_art.iter().find(|(k, _)| *k == column.key).map(|(_, a)| a.clone());
                LegendEntry { art, pattern: cols.part_pattern(spec, &column.key), ..LegendEntry::new(column.label.as_ref(), colour) }
                    .toggles(column.key.clone(), &spec.hidden)
                    .sized(Some(part_total(t, &drawn, c)))
            })
            .chain(other)
            .collect()
    } else {
        Vec::new()
    };
    let side_w = if side { widget_core::paint::legend_side_width(&legend_entries, cx) } else { 0.0 };
    let plot_body = if side { Rect::new(body.x0, body.y0, (body.x1 - side_w - side_gap).max(body.x0), body.y1) } else { body };
    let mut name_widths = prior.as_mut().map(|p| std::mem::take(&mut p.name_widths)).unwrap_or_default();
    let was_short = prior.as_ref().map(|p| p.geo.short);
    let mut geo_of = |drawn: &[usize], prior: Option<&Prior<'_>>| match prior {
        Some(p) if same_geometry_inputs((&p.rows.model.rows, &p.drawn), (t, drawn), &cols) => p.geo.clone(),
        _ => geometry(model, &cols, drawn, (plot_body, plot_body.width() + if side { 0.0 } else { pad2 }), state, was_short, cx, &mut name_widths),
    };
    let mut geo = geo_of(&drawn, prior.as_ref());

    let headed = match form {
        Form::Paired => spec.left_header.is_some() || spec.right_header.is_some() || spec.name_header.is_some(),
        Form::Net => spec.name_header.is_some() || spec.bar_header.is_some(),
        _ => false,
    };
    let has_caption = !headed && spec.caption.is_some();
    let caption_width = plot_body.width();
    let caption_text = has_caption.then(|| prior.as_mut().and_then(|p| p.caption_text.take()).unwrap_or_else(|| caption_text(spec, caption_width, cx)));
    let caption_lines = caption_text.as_ref().map_or(1, CaptionText::lines) as f32;
    let caption_h = if headed { st.head_height } else if has_caption { st.caption_height * caption_lines } else { 0.0 };
    let note = spec.readout_header.as_deref().filter(|_| !geo.share_detail && (keyed_race || keyed_parts && form == Form::Shares) && w >= st.readout_narrow_below);
    let fold_lines = widget_core::paint::legend_lines(if side { LegendAt::Side } else { LegendAt::Top }, if side { h - st.pad_top - st.pad_bottom } else { h }, cx);
    let band_w = geo.right - geo.left;
    let legend_entries = widget_core::paint::legend_fit(legend_entries, if side { side_w } else { band_w }, widget_core::paint::Fold { lines: fold_lines, open: state.legend_open }, if side { None } else { note }, legend_at, cx);
    let band: &[LegendEntry] = if side { &[] } else { &legend_entries };
    let legend_h = if band.is_empty() && note.is_none() || !keyed {
        0.0
    } else {
        legend_height(band, band_w, h, note, cx)
    };
    let name_style = cx.ty(st.name_font);
    let wrapped = st.row_height + name_style.line_height;
    let wraps = |geo: &Geo, i: usize| {
        let drawn = cell(t, i, cols.name).text().map(|name| name_of(name).drawn).filter(|_| form != Form::Split && geo.name_w > 0.0 && (spec.require_names || !cell(t, i, cols.art).art().is_some_and(Art::is_flag)));
        let width = |text: &str| cx.text.width(text, &name_style);
        drawn.is_some_and(|name| width(&name) > geo.name_w && name.split_whitespace().next().is_some_and(|word| width(word) <= geo.name_w))
    };
    let height_of = |geo: &Geo, i: usize, row_h: f32| {
        if is_section(t, &cols, i) {
            if state.expanded && cell(t, i, cols.art).art().is_some() {
                return cx.styles.table.media_art_w + st.flag_gap + st.flag_gap;
            }
            return st.section_height;
        }
        let title = if wraps(geo, i) { wrapped - st.row_height + row_h } else { row_h };
        if geo.share_detail { title + st.row_height } else { title }
    };
    let rows_h: f32 = drawn.iter().map(|&i| height_of(&geo, i, st.row_height)).sum();
    let room_beside = |axis_h: f32| h - st.pad_top - caption_h - legend_h - st.pad_bottom - axis_h;
    let axis_unit = spec.unit.as_deref().filter(|&unit| {
        use widget_core::frame::{FOOT_TOTAL, Phrase};
        form == Form::Race && !cx.footer.is_some_and(|foot| {
            foot.total.as_ref().is_some_and(|total| total.shown() && total.unit.as_deref() == Some(unit) && cx.offers(FOOT_TOTAL))
                || foot.scope.as_ref().is_some_and(|scope| scope.phrases.iter().any(|phrase| match phrase {
                    Phrase::Words(words) | Phrase::Ranked { by: Some(words), .. } => words.eq_ignore_ascii_case(unit),
                    _ => false,
                }))
        })
    });
    let unit_h = if axis_unit.is_some() { cx.ty(TypeRole::Label).line_height.ceil() } else { 0.0 };
    let axis_full = st.axis_height + unit_h;
    let want_axis = match spec.axis {
        AxisChoice::On => true,
        AxisChoice::Off => false,
        AxisChoice::Auto => form == Form::Race && (!keyed_race || rows_h <= room_beside(axis_full)),
    } && w >= st.axis_min_width
        && (rows_h <= room_beside(axis_full) || room_beside(axis_full) >= st.row_height * st.axis_min_rows_count as f32);
    let axis_h = if want_axis { axis_full } else { 0.0 };
    widget_core::states::withhold(&spec.warnings, Some(model.hour));
    let caption_top = body.y0 + st.pad_top;
    let legend_top = caption_top + caption_h;
    let rows_top = legend_top + if on_top { legend_h } else { 0.0 };
    let rows_bottom = (body.y1 - st.pad_bottom - axis_h - if on_top { 0.0 } else { legend_h }).max(rows_top + 1.0);
    let viewport = rows_bottom - rows_top;

    let sectioned = state.expanded && drawn.iter().any(|&i| is_section(t, &cols, i));
    let row_h = if form == Form::Race && (spec.ranks || sectioned) && spec.top.is_none() && !drawn.is_empty() {
        let spare = (viewport - rows_h).max(0.0);
        (st.row_height + (spare / drawn.len() as f32).floor()).min(cx.styles.table.row_height.comfortable).max(st.row_height)
    } else {
        st.row_height
    };
    let contenders = data_rows(t, &cols);
    let listed = |drawn: &[usize]| drawn.iter().filter(|&&i| !is_section(t, &cols, i)).count();
    let topped = listed(&drawn);
    let more = topped < contenders;
    let grown = spec.top.filter(|_| more && widget_core::natural::page(&cx.styles.frame, (body.width(), body.height()))).and_then(|top| {
        let spare = ((viewport - rows_h) / row_h).floor();
        (spare >= 1.0).then(|| top.saturating_add(spare as u32).min(u32::try_from(contenders).unwrap_or(u32::MAX)))
    });
    let fit_whole = |rows: &[usize]| rows.iter().map(|&i| height_of(&geo, i, row_h)).sum::<f32>() <= viewport + rows.len() as f32 * cx.styles.frame.row_tighten;
    let ranked_top = spec.top.or(spec.counted.map(|(top, _)| top));
    let cut = ranked_top.filter(|_| grown.is_none() && !fit_whole(&drawn)).map(|top| (1..top).rev().find(|&n| fit_whole(&drawn_rows(t, &cols, Some(n), followed))).unwrap_or(1));
    let grown = grown.or(cut);
    if let Some(n) = grown {
        drawn = drawn_rows(t, &cols, Some(n), followed);
        geo = geo_of(&drawn, None);
    }
    let shown = drawn.len();
    let bar_h = match form {
        Form::Net => st.net_bar_height,
        Form::Paired => st.paired_bar_height,
        Form::Shares => st.share_bar_height,
        Form::Stacked => st.stacked_bar_height,
        Form::StackedPair => st.stacked_pair_bar_height,
        Form::Race | Form::Split => st.bar_height,
    };

    tops.reserve(shown);
    let mut y = 0.0;
    for &i in &drawn {
        let rh = height_of(&geo, i, row_h);
        tops.push((y, rh));
        y += rh;
    }
    let tall = rows_top - body.y0 + rows_h + st.pad_bottom + axis_h + if on_top { 0.0 } else { legend_h };
    let (extent, trim) = widget_core::list::stack(&mut tops, y, viewport, cx.styles.frame.row_tighten);
    let row_h = widget_core::list::whole(row_h) - trim;
    let (scroll, window) = {
        let track = widget_core::list::spans(&tops, extent, viewport);
        let scroll = track.clamp(state.list.scroll.at());
        (scroll, track.window(scroll))
    };

    let drawn_right = match form {
        Form::Paired if geo.show_readout => geo.readout_x + geo.readout_w,
        Form::Paired => geo.pair_x + geo.gutter_right,
        Form::Net if geo.show_pair => geo.pair_x + geo.pair_w,
        Form::Net => geo.readout_x + geo.readout_w,
        _ => geo.right,
    };
    let still = listed(&drawn) < contenders;
    let every = more.then(|| tall + (contenders - topped) as f32 * st.row_height);
    let tall = if still { tall } else { tall - rows_h + y };
    let natural = match form {
        _ if fills(form, state) => widget_core::natural::Natural::tall(tall),
        Form::Split | Form::Shares if drawn_right + cx.styles.frame.fit_slack >= geo.right => widget_core::natural::Natural::tall(tall),
        Form::Split | Form::Shares => widget_core::natural::Natural::size(drawn_right + (body.x1 - geo.right) - body.x0, tall),
        _ => widget_core::natural::Natural::size(((geo.plot_left - body.x0) + st.track_max_width + (drawn_right - geo.plot_right) + (body.x1 - geo.right) - geo.held).ceil(), tall),
    }
    .growing(still)
    .every(every);

    let next_rows = next.map(|n| (&n.rows, if n.rows.columns() == t.columns() { cols.clone() } else { cols.mapped(t, &n.rows) }, &n.spec.0));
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
        for &i in &drawn {
            let now = magnitude(value_at(t, i, pick(&cols)));
            let later = next_value(i, &t.rows()[i].key, pick).or(now);
            let f = |v: Option<f32>| v.map_or(0.0, |v| if abs { v.abs() } else { v.max(0.0) });
            from = from.max(f(now));
            to = to.max(f(later));
        }
        Tween::new(from, to)
    };
    let fixed = spec.scale_max.map(|f| f.approx_f64() as f32).filter(|v| *v > 0.0);
    let whole = whole_ticks(&spec.axis_format);
    let tick_count = cx.styles.time_chart.y_tick_count;
    match form {
        Form::Race => {
            let mut data = span_max(|c| c.value, false);
            let target = span_max(|c| c.target, false);
            data = Tween::new(data.from.max(target.from), data.to.max(target.to));
            let hi = fixed.unwrap_or_else(|| if want_axis { nice_ceiling(f64::from(data.from), tick_count, whole) as f32 } else { data.from });
            let hi = if hi > 0.0 { hi } else { 1.0 };
            axes.push(AxisPlace { origin: geo.plot_left, sign: 1.0, span: geo.plot_right - geo.plot_left, target: hi, data: if fixed.is_some() { Tween::new(hi.max(data.from), hi.max(data.to)) } else { data } });
        }
        Form::Shares if spec.counts => {
            let data = span_max(|c| c.whole, false);
            let hi = if data.from > 0.0 { data.from } else { 1.0 };
            axes.push(AxisPlace { origin: geo.plot_left, sign: 1.0, span: geo.plot_right - geo.plot_left, target: hi, data });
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
            let d = if fixed.is_some() { Tween::new(hi.max(data.from), hi.max(data.to)) } else { data };
            let (left_origin, right_origin) = (geo.centre - geo.gap, geo.centre + cx.hairline() + geo.gap);
            axes.push(AxisPlace { origin: left_origin, sign: -1.0, span: left_origin - geo.plot_left, target: hi, data: d });
            axes.push(AxisPlace { origin: right_origin, sign: 1.0, span: geo.plot_right - right_origin, target: hi, data: d });
        }
        Form::StackedPair => {
            let l = span_max(|c| c.left, false);
            let r = span_max(|c| c.right, false);
            let data = Tween::new(l.from.max(r.from), l.to.max(r.to));
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            axes.push(AxisPlace { origin: geo.plot_left, sign: 1.0, span: geo.plot_right - geo.plot_left, target: hi, data: if fixed.is_some() { Tween::new(hi.max(data.from), hi.max(data.to)) } else { data } });
        }
        Form::Split => {
            let l = span_max(|c| c.value, false);
            let r = span_max(|c| c.opp_value, false);
            let data = Tween::new(l.from.max(r.from), l.to.max(r.to));
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            let d = if fixed.is_some() { Tween::new(hi.max(data.from), hi.max(data.to)) } else { data };
            axes.push(AxisPlace { origin: geo.plot_right, sign: -1.0, span: geo.plot_right - geo.plot_left, target: hi, data: d });
            axes.push(AxisPlace { origin: geo.right_plot_left, sign: 1.0, span: geo.right_plot_right - geo.right_plot_left, target: hi, data: d });
        }
        Form::Net => {
            let data = span_max(|c| c.value, true);
            let hi = fixed.unwrap_or(data.from);
            let hi = if hi > 0.0 { hi } else { 1.0 };
            let span = f32::midpoint(geo.plot_right - geo.plot_left, 0.0);
            axes.push(AxisPlace { origin: geo.centre, sign: 1.0, span, target: hi, data: if fixed.is_some() { Tween::new(hi.max(data.from), hi.max(data.to)) } else { data } });
        }
    }

    for a in &mut axes {
        a.span = a.span.max(0.0);
    }
    let rows_end = rows_top + window.min(viewport);
    let mut ticks_kept = false;
    let ticks = (want_axis && form == Form::Race).then(|| {
        let a = axes[0];
        let earlier = prior.as_mut().and_then(|p| {
            let same = p.axes.first().is_some_and(|b| b.target == a.target && b.scale() == a.scale());
            p.ticks.take_if(|t| same && t.top == rows_end && t.height == st.axis_height)
        });
        ticks_kept = earlier.is_some();
        earlier.unwrap_or_else(|| {
            let at = ticks(0.0, f64::from(a.target), tick_count, whole);
            let list: Vec<(Decimal, ShapedText)> = at.iter().zip(tick_labels(&at, &spec.axis_format)).map(|(d, label)| (*d, cx.shape(&label, TypeRole::Label, None))).collect();
            let every = label_every(&list, &a, st.value_gap);
            AxisTicks { top: rows_end, height: st.axis_height, ticks: list, every }
        })
    });
    let axis_unit = ticks.as_ref().zip(axis_unit).map(|(_, unit)| {
        let unit = cx.fit_whole(unit, TypeRole::Label, (geo.plot_right - geo.plot_left).max(0.0));
        let x = (f32::midpoint(geo.plot_left, geo.plot_right) - f32::midpoint(unit.width, 0.0)).max(geo.plot_left);
        (x.round(), unit)
    });
    let caption = has_caption.then(|| Rect::new(geo.left, caption_top, geo.right, legend_top));
    let band_rect = Rect::new(geo.left, legend_top, geo.right, legend_top + legend_h);
    let legend_note = (side && legend_h > 0.0).then_some(band_rect);
    let legend = match legend_at {
        LegendAt::Side if keyed && !legend_entries.is_empty() => Some((Rect::new((geo.right + side_gap).min(body.x1), rows_top, body.x1, rows_bottom), legend_entries)),
        LegendAt::Side => None,
        LegendAt::Top => (legend_h > 0.0).then_some((band_rect, legend_entries)),
        LegendAt::Bottom => (legend_h > 0.0).then(|| (Rect::new(geo.left, rows_end + axis_h, geo.right, rows_end + axis_h + legend_h), legend_entries)),
    };
    let readout_note = spec.readout_header.as_deref().filter(|_| matches!(spec.form, Form::Race | Form::Shares) && geo.show_readout && legend_at != LegendAt::Side);
    let legend_stops = legend.as_ref().map(|(r, e)| widget_core::legend_toggle::stops(e, &widget_core::paint::legend_places(e, *r, readout_note, legend_at, cx), BarTarget::Legend)).unwrap_or_default();
    let head_rect = headed.then(|| Rect::new(geo.left, caption_top, geo.right, legend_top));
    let heads = head_rect.map(|rect| heads(model, &cols, state, rect, &geo, cx)).unwrap_or_default();
    let chrome = prior
        .as_ref()
        .filter(|p| {
            p.caption == caption
                && p.caption_text == caption_text
                && p.legend == legend
                && p.heads == heads
                && p.geo == geo
                && p.rows_top == rows_top
                && p.viewport == viewport
                && p.window == window
                && p.extent.min(p.viewport) == extent.min(viewport)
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

    let placing = |a: &AxisPlace| (a.origin, a.sign, a.scale());
    let same_axes = |p: &Prior<'_>| p.axes.len() == axes.len() && p.axes.iter().zip(&axes).all(|(a, b)| placing(a) == placing(b));
    let mut reuse = prior.and_then(|p| (same_fold && p.geo == geo && same_axes(&p) && p.row_height == row_h && p.bar_height == bar_h).then_some(p.rows));
    let order = ordered(model, &cols, &drawn, sorted_by(spec, state));
    let mut slots = Vec::new();
    if !order.is_empty() {
        slots.resize(shown, 0);
        for (slot, &m) in order.iter().enumerate() {
            slots[m] = slot;
        }
    }
    let first = tops.partition_point(|(top, rh)| top + rh <= scroll);
    let end = first + tops[first..shown].partition_point(|(top, _)| *top < scroll + window);
    let slot_of = |key: &RowKey| t.position(key).filter(|&m| !is_section(t, &cols, m)).and_then(|m| drawn.iter().position(|&i| i == m)).map(|k| slots.get(k).copied().unwrap_or(k));
    let focused = state.list.focus.as_ref().filter(|_| state.list.keyboard).and_then(BarTarget::row).and_then(slot_of);
    let kept = spec.followed.as_ref().and_then(slot_of).and_then(|f| widget_core::list::kept_in_sight(f, tops[f].1, first..end, |i| tops[i], (scroll, window)).filter(|&(at, _)| Some(at) != focused).map(|(at, top)| (at, f, top)));
    for i in first..end {
        let (slot, span) = match kept {
            Some((at, f, top)) if at == i => (f, (top, tops[f].1)),
            _ => (i, tops[i]),
        };
        let k = order.get(slot).copied().unwrap_or(slot);
        let at = (drawn[k], slot, slot + 1 == shown);
        let taken = reuse.as_mut().map_or(Taken::Nothing, |r| r.take(t, &cols, next, at, span));
        let placed = match taken {
            Taken::Whole(p) => p,
            Taken::Head(p) => place(model, &cols, &next_rows, at, span, body, &geo, &axes, bar_h, (state, &before), cx, Some(p)),
            Taken::Nothing => place(model, &cols, &next_rows, at, span, body, &geo, &axes, bar_h, (state, &before), cx, None),
        };
        let mut placed = Placed { held: kept.is_some_and(|(at, ..)| at == i), ..placed };
        let gap = widget_core::paint::rank_gap((geo.left, geo.right), span.1, false, cx).1;
        placed.marks.retain(|m| !matches!(m, Mark::Rule { role, .. } if *role == gap));
        if let Some((at, f, _)) = kept.filter(|&(at, f, _)| at == i && f != at) {
            let (rect, role) = widget_core::paint::rank_gap((geo.left, geo.right), span.1, f < at, cx);
            placed.marks.push(Mark::Rule { rect, role });
        } else if order.is_empty() && k > 0 && drawn[k] > drawn[k - 1] + 1 {
            placed.marks.push(Mark::Rule { rect: widget_core::paint::rank_gap((geo.left, geo.right), span.1, false, cx).0, role: gap });
        }
        visible.push(placed);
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
        drawn,
        shown,
        grown,
        rows_top,
        viewport,
        window,
        extent,
        scroll,
        axes,
        ticks,
        axis_unit,
        caption,
        caption_text,
        legend,
        legend_at,
        legend_note,
        legend_stops,
        heads,
        head_rect,
        order,
        slots,
        visible,
        kept,
        chrome,
        spare,
        name_widths,
        natural,
    }
}

fn ordered(model: &BarsModel, cols: &Cols, drawn: &[usize], sort: Option<(Head, Direction)>) -> Vec<usize> {
    let spec = &model.spec.0;
    let t = &model.rows;
    let Some((head, direction)) = sort else { return Vec::new() };
    if spec.order == Some(head) && direction == Direction::Descending || drawn.iter().any(|&i| is_section(t, cols, i)) {
        return Vec::new();
    }
    let missing = unrecorded();
    let name = |k: usize| cell(t, drawn[k], cols.name).text().and_then(TextValue::text).map_or_else(String::new, |x| x.as_str().to_lowercase());
    let value = |k: usize, c: Option<usize>| value_at(t, drawn[k], c).unwrap_or(&missing);
    let key = |k: usize| &t.rows()[drawn[k]].key;
    let mut order: Vec<usize> = (0..drawn.len()).collect();
    match head {
        Head::Name => order.sort_by(|&a, &b| {
            let by = name(a).cmp(&name(b));
            if direction == Direction::Descending { by.reverse() } else { by }.then_with(|| key(a).cmp(key(b)))
        }),
        Head::Left | Head::Right => {
            let c = if head == Head::Left { cols.left } else { cols.right };
            order.sort_by(|&a, &b| compare_rows((value(a, c), &name(a), key(a)), (value(b, c), &name(b), key(b)), direction));
        }
        Head::Ratio => {
            let ratios: Vec<Ratio> = (0..drawn.len()).map(|k| Ratio::of(value(k, cols.left), value(k, cols.right))).collect();
            order.sort_by(|&a, &b| ratios[a].order(&ratios[b], direction).then_with(|| name(a).cmp(&name(b))).then_with(|| key(a).cmp(key(b))));
        }
    }
    order
}

pub(crate) const SWATCH_LEFT: Paint = Paint::Series(1);
pub(crate) const SWATCH_RIGHT: Paint = Paint::Series(0);

struct HeadRow<'a, 'b> {
    cx: &'a Ctx<'b>,
    rect: Rect,
    sort: Option<(Head, Direction)>,
    cues: bool,
    out: Vec<HeadPlace>,
}

impl HeadRow<'_, '_> {
    fn ink(&self, head: Option<Head>) -> Color {
        let st = &self.cx.styles.bars;
        if head.is_some() && self.sort.map(|(h, _)| h) == head { self.cx.ink(st.sorted_head_ink) } else { self.cx.ink(st.head_ink) }
    }

    fn arrow(&self, head: Option<Head>) -> Option<Direction> {
        self.sort.filter(|(h, _)| Some(*h) == head).map(|(_, d)| d)
    }

    fn cue(&self, head: Option<Head>) -> Option<Direction> {
        head.filter(|_| self.cues && self.arrow(head).is_none()).map(first_direction)
    }

    fn arrowed(&self, head: Option<Head>) -> f32 {
        self.arrow(head).map_or(0.0, |_| self.cx.styles.table.sort_arrow_width)
    }

    fn swatch(&self, short: bool) -> f32 {
        let st = &self.cx.styles.bars;
        if short { st.swatch_short } else { st.swatch }.min(self.rect.height())
    }

    fn drawn(&self, head: Option<Head>, label: &str, swatch: bool, short: bool) -> f32 {
        let (cx, st) = (self.cx, &self.cx.styles.bars);
        let fixed = self.arrowed(head) + if swatch { self.swatch(short) + st.swatch_gap } else { 0.0 };
        fixed + cx.text.width(label, &cx.ty(st.head_font))
    }

    #[expect(clippy::too_many_arguments, reason = "one head places its label, swatch and sort arrow inside its own span")]
    fn place(&mut self, head: Option<Head>, label: Option<&str>, name: &str, span: (f32, f32), end: bool, swatch: Option<(Paint, bool)>, swatch_first: bool) {
        let cx = self.cx;
        let st = &cx.styles.bars;
        let arrow_w = cx.styles.table.sort_arrow_width;
        let arrow = self.arrow(head);
        let room = (span.1 - span.0).max(0.0);
        let sw = swatch.map(|(paint, short)| (paint, self.swatch(short)));
        let fixed = self.arrowed(head) + sw.map_or(0.0, |(_, w)| w + st.swatch_gap);
        let text = label.map(|l| cx.shape(l, st.head_font, Some((room - fixed).max(0.0))));
        let block = fixed - self.arrowed(head) + text.as_ref().map_or(0.0, |t| t.width);
        let cue = self.cue(head).filter(|_| text.as_ref().is_some_and(|t| !t.glyphs.is_empty()) && room - block >= arrow_w);
        let mut x = if end { span.1 - block } else { span.0 };
        let mid = f32::midpoint(self.rect.y0, self.rect.y1);
        let at = (if end { x - f32::midpoint(arrow_w, 0.0) } else { x + block + f32::midpoint(arrow_w, 0.0) }).round();
        let (arrow_x, cue_x) = (arrow.map(|d| (at, d)), cue.map(|d| (at, d)));
        let swatch_at = |x: f32, (paint, size): (Paint, f32)| (Rect::from_size(x.round(), (mid - f32::midpoint(size, 0.0)).round(), size, size), paint.resolve(cx.tokens));
        let mut swatch_rect = None;
        if swatch_first && let Some(s) = sw {
            swatch_rect = Some(swatch_at(x, s));
            x += s.1 + st.swatch_gap;
        }
        let text_x = x.round();
        x += text.as_ref().map_or(0.0, |t| t.width);
        if !swatch_first && let Some(s) = sw {
            swatch_rect = Some(swatch_at(x + st.swatch_gap, s));
        }
        let ink = self.ink(head);
        self.out.push(HeadPlace { head, text, x: text_x, swatch: swatch_rect, arrow: arrow_x, cue: cue_x, ink, rect: Rect::new(span.0, self.rect.y0, span.1, self.rect.y1), name: name.to_owned(), whole: label == Some(name) });
    }
}

fn heads(model: &BarsModel, cols: &Cols, state: &BarsState, rect: Rect, g: &Geo, cx: &Ctx<'_>) -> Vec<HeadPlace> {
    let spec = &model.spec.0;
    let t = &model.rows;
    let band = Rect::new(rect.x0, (rect.y1 - cx.styles.bars.head_height).max(rect.y0), rect.x1, rect.y1);
    let mut row = HeadRow { cx, rect: band, sort: sorted_by(spec, state), cues: spec.form == Form::Paired && !g.short, out: Vec::new() };
    let label = |c: Option<usize>| c.map(|c| t.columns()[c].label.to_string());
    match spec.form {
        Form::Paired => {
            let name = spec.name_header.as_deref().unwrap_or_default();
            let named = !g.short && !name.is_empty();
            let left = spec.left_header.as_deref().unwrap_or_default();
            let right = spec.right_header.as_deref().unwrap_or_default();
            let lv = g.plot_left - g.gap - g.gutter_left;
            let head_gap = f32::midpoint(cx.styles.legend.entry_gap, 0.0);
            let (mut left_span, right_span) = ((lv, g.centre - head_gap), (g.centre + head_gap, g.pair_x + g.gutter_right));
            let widest_left = if named { left_span } else { (g.name_x, left_span.1) };
            let fits = |head: Head, label: &str, swatch: bool, (x0, x1): (f32, f32)| row.drawn(Some(head), label, swatch, g.short) <= x1 - x0;
            let tiers = crate::ratio::heads(left, right);
            let joint = tiers.iter().find_map(|(l, r)| [true, false].into_iter().find(|&swatch| fits(Head::Left, l, swatch, widest_left) && fits(Head::Right, r, swatch, right_span)).map(|swatch| ((Some(l.as_str()), swatch), (Some(r.as_str()), swatch))));
            let (lefts, rights): (Vec<&str>, Vec<&str>) = tiers.iter().map(|(l, r)| (l.as_str(), r.as_str())).unzip();
            let ((left_said, left_swatch), (right_said, right_swatch)) = joint.unwrap_or_else(|| (first_fit(&lefts, |l, swatch| fits(Head::Left, l, swatch, widest_left)), first_fit(&rights, |r, swatch| fits(Head::Right, r, swatch, right_span))));
            if let Some(l) = left_said.filter(|_| !named) {
                left_span.0 = left_span.0.min(left_span.1 - row.drawn(Some(Head::Left), l, left_swatch, g.short)).floor();
            }
            row.place(Some(Head::Name), named.then_some(name), name, (g.name_x, (g.name_x + g.name_w).min(left_span.0).max(g.name_x)), false, None, false);
            row.place(Some(Head::Left), left_said, left, left_span, true, left_swatch.then_some((SWATCH_LEFT, g.short)), true);
            row.place(Some(Head::Right), right_said, right, right_span, false, right_swatch.then_some((SWATCH_RIGHT, g.short)), false);
            if g.show_readout {
                let named = crate::ratio::named(left, right);
                let span = (g.readout_x, g.readout_x + g.readout_w);
                let room = g.readout_w - cx.styles.table.sort_arrow_width;
                let fits = |label: &str| cx.text.width(label, &cx.ty(cx.styles.bars.head_font)) <= room;
                let said = [named.as_str(), crate::ratio::RATIO].into_iter().find(|label| fits(label));
                row.place(Some(Head::Ratio), said, &named, span, false, None, false);
            }
        }
        Form::Net => {
            let name = spec.name_header.as_deref().unwrap_or_default();
            let name_x0 = g.name_x - g.media_w - if g.media_w > 0.0 { cx.styles.bars.flag_gap } else { 0.0 };
            row.place(None, (!name.is_empty()).then_some(name), name, (name_x0, g.name_x + g.name_w), false, None, false);
            let net = label(cols.value);
            if let Some((full, short)) = &spec.bar_header {
                let style = cx.ty(cx.styles.bars.head_font);
                let gap = cx.styles.bars.name_gap;
                let after = row.out.last().and_then(|h| h.text.as_ref().map(|t| h.x + t.width + gap)).unwrap_or(g.plot_left);
                let before = g.readout_x - gap;
                let (from, to) = (after.min(g.plot_left), before.max(g.plot_right));
                let tried: &[&str] = if g.short { &[short] } else { &[full, short] };
                let said = tried.iter().copied().find(|s| cx.text.width(s, &style) <= to - from);
                let shaped = said.map_or_else(|| cx.shape("", cx.styles.bars.head_font, Some(0.0)), |s| cx.shape(s, cx.styles.bars.head_font, None));
                let x = g.plot_left.min(to - shaped.width).max(from).round();
                row.out.push(HeadPlace { head: None, text: Some(shaped), x, swatch: None, arrow: None, cue: None, ink: row.ink(None), rect: Rect::new(g.plot_left, rect.y0, g.plot_right, rect.y1), name: full.to_string(), whole: said == Some(&**full) });
            }
            if let Some(net) = net {
                row.place(None, Some(&net), &net, (g.readout_x, g.readout_x + g.readout_w), false, None, false);
            }
            if g.show_pair {
                let col_w = f32::midpoint(g.pair_w - cx.styles.bars.net_gap, 0.0);
                for (c, x0) in [(cols.inflow, g.pair_x), (cols.outflow, g.pair_x + g.pair_w - col_w)] {
                    if let Some(l) = label(c) {
                        row.place(None, Some(&l), &l, (x0, x0 + col_w), false, None, false);
                    }
                }
            }
        }
        _ => {}
    }
    for head in &mut row.out {
        head.rect.y0 = rect.y0;
    }
    row.out
}

fn said_width(t: &Table, cols: &Cols, rows: &[usize], room: f32, cx: &Ctx<'_>) -> f32 {
    rows.iter().filter_map(|&i| cell(t, i, cols.readout).text()).map(|said| cx.fit_joined(&text_of(said).drawn, TypeRole::Data, room).width).fold(0.0, f32::max)
}

fn readout_width(t: &Table, cols: &Cols, rows: &[usize], cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.bars;
    let style = cx.ty(TypeRole::Data);
    let mut widest: f32 = 0.0;
    for &i in rows {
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
    rows: &[usize],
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
    let mut lengths: Vec<(usize, usize)> = rows.iter().copied()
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

pub fn shown_value(v: &Value, format: &Format, short: bool) -> Formatted {
    if short {
        widget_core::format::format_value(v, format, &FormatOptions { compact: true, ..FormatOptions::default() }).unwrap_or_else(|_| formatted(v, format))
    } else {
        formatted(v, format)
    }
}

fn sample_value_width(t: &Table, col: Option<usize>, rows: &[usize], sample: usize, short: bool, role: TypeRole, cx: &Ctx<'_>) -> f32 {
    let Some(c) = col else { return 0.0 };
    let fmt = &t.columns()[c].format;
    let style = cx.ty(role);
    let mut lengths: Vec<(usize, usize)> = rows.iter().copied()
        .filter_map(|i| match t.cell(i, c) {
            Cell::Value(v) => Some((i, v.measured().map_or(1, |f| f.approx_f64().abs() as usize))),
            _ => None,
        })
        .collect();
    let mut widest = 0.0f32;
    for &(i, _) in longest_indices(&mut lengths, sample) {
        let Cell::Value(v) = t.cell(i, c) else { continue };
        widest = widest.max(cx.text.width(&shown_value(v, fmt, short).drawn, &style));
    }
    widest
}

fn drawn_width(g: &Geo, t: &Table, col: Option<usize>, rows: &[usize], role: TypeRole, cx: &Ctx<'_>) -> f32 {
    let Some(c) = col else { return 0.0 };
    let format = &t.columns()[c].format;
    let shown: Vec<String> = rows.iter().filter_map(|&i| t.cell(i, c).value()).map(|v| g.figure(v, format).drawn).collect();
    cx.text.widest(shown.iter().map(String::as_str), &cx.ty(role))
}

fn widest_value(t: &Table, col: Option<usize>, rows: &[usize], short: bool, role: TypeRole, cx: &Ctx<'_>) -> f32 {
    let Some(c) = col else { return 0.0 };
    let fmt = &t.columns()[c].format;
    let style = cx.ty(role);
    rows.iter().copied().filter_map(|i| t.cell(i, c).value()).map(|v| cx.text.width(&shown_value(v, fmt, short).drawn, &style)).fold(0.0, f32::max)
}

fn widest_ratio(t: &Table, cols: &Cols, rows: &[usize], sample: usize, decimals: u8, cx: &Ctx<'_>) -> f32 {
    let (Some(l), Some(r)) = (cols.left, cols.right) else { return 0.0 };
    let texts: Vec<String> = rows.iter().copied().filter_map(|i| Some(Ratio::of(t.cell(i, l).value()?, t.cell(i, r).value()?).text(decimals))).collect();
    let mut lengths: Vec<(usize, usize)> = texts.iter().enumerate().map(|(i, text)| (i, text.chars().count())).collect();
    let style = cx.ty(RATIO_FONT);
    longest_indices(&mut lengths, sample).iter().map(|&(i, _)| cx.text.width(&texts[i], &style)).fold(0.0, f32::max)
}

const RATIO_FONT: TypeRole = TypeRole::Data;

#[expect(clippy::too_many_arguments, reason = "geometry reads every part of the body once and keeps the measured names")]
fn geometry(model: &BarsModel, cols: &Cols, rows: &[usize], (body, w): (Rect, f32), state: &BarsState, was_short: Option<bool>, cx: &Ctx<'_>, name_widths: &mut Vec<(TextValue, f32)>) -> Geo {
    let st: &BarsStyle = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let sample = st.name_sample_count as usize;
    let left = body.x0;
    let opens = rows.iter().copied().any(|i| crate::family::act(model, cols, i, cx).is_some());
    let right = body.x1 - if opens { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
    let withheld = spec.unranked.is_some() && !cols.rank.is_some_and(|c| rows.iter().copied().any(|i| t.cell(i, c).int().is_some()));
    let ranked = spec.ranks && !withheld;
    let slots = &cx.styles.ranked_row;
    let rank_w = if ranked { slots.rank_width + slots.rank_cue_width + slots.flag_gap } else { 0.0 };
    let reading = !fills(spec.form, state);
    let has_media = |column: Option<usize>| column.is_some_and(|c| rows.iter().any(|&i| !matches!(t.cell(i, c), Cell::Empty) && !is_section(t, cols, i)));
    let media = has_media(cols.art) || has_media(cols.opp_art);
    let section_icon = state.expanded && spec.form == Form::Net && rows.first().is_some_and(|&i| is_section(t, cols, i) && cell(t, i, cols.art).art().is_some());
    let indent = if section_icon { cx.styles.table.media_art_w + st.flag_gap } else { 0.0 };
    let media_w = match (media, spec.form) {
        (false, _) => 0.0,
        (true, Form::Net) => st.net_art_size,
        (true, _) => st.flag_w,
    };
    let paired = spec.form == Form::Race && rows.iter().copied().any(|i| cell(t, i, cols.opp_art).art().is_some());
    let media_w = if paired { media_w + st.pair_gap + cx.text.width(PAIRED, &cx.ty(st.name_font)) + st.pair_gap + st.flag_w } else { media_w };
    let media_gap = if media { st.flag_gap } else { 0.0 };
    let inset = st.selected_edge + cx.space(scene_style::SpaceRole::Xs);
    let media_inset = if media { inset } else { 0.0 };
    let media_x = left + indent + rank_w.max(media_inset);
    let name_x = media_x + media_w + media_gap;
    let after_name = |width: f32, gap: f32| if width > 0.0 { name_x + width + gap } else { name_x };
    let any_readout = cols.readout.is_some_and(|c| rows.iter().copied().any(|i| !matches!(t.cell(i, c), Cell::Empty)));
    let mut g = Geo { left, right, rank_x: left + inset, media_x, media_w, name_x, centre: (f32::midpoint(left, right)).round(), ranked, ..Geo::default() };
    g.readout_x = right;
    g.right_plot_left = g.centre;
    g.right_plot_right = right;
    g.right_name_x = right;
    let ratio = |r: f32| (r * w).round();
    let keep = cx.styles.frame.plot_least;
    let header = match spec.form {
        Form::Net => spec.name_header.as_deref().map_or(0.0, |h| cx.text.width(h, &cx.ty(st.head_font)) - media_w - media_gap),
        Form::Paired => spec.name_header.as_deref().map_or(0.0, |h| cx.text.width(h, &cx.ty(st.head_font))),
        _ => 0.0,
    };
    let opponent = (spec.form == Form::Split).then_some((cols.opp_name, cols.opp_art));
    let sides = std::iter::once((cols.name, cols.art)).chain(opponent);
    let mut flag_names = true;
    let mut has_name = false;
    let mut flagged: Vec<String> = Vec::new();
    for (name, art) in sides {
        for &i in rows {
            let Some(text) = cell(t, i, name).text() else { continue };
            if is_section(t, cols, i) {
                continue;
            }
            has_name = true;
            if !cell(t, i, art).art().is_some_and(Art::is_flag) {
                flag_names = false;
            } else if cx.names {
                let alt = if name == cols.name { alt_of(t, cols, i) } else { None };
                let label = widget_core::format::name_or_tag(name_of(text), alt);
                flagged.push(label.drawn);
            }
        }
    }
    let flag_names = flag_names && has_name && !spec.require_names;
    let flags_alone = flag_names && !state.expanded && matches!(spec.form, Form::Stacked | Form::Shares) && !cols.parts.is_empty();
    let flag_width = cx.text.widest(flagged.iter().map(String::as_str), &cx.ty(st.name_font));
    let flag_least = cx.least_widest(&flagged, st.name_font);
    let named_keep = |room: f32| cx.styles.frame.named_plot_least.min((room * cx.styles.frame.plot_least_ratio).floor()).max(keep);
    let widest = if flag_names {
        flag_width
    } else if spec.form == Form::Split {
        let named = |c: Option<usize>| rows.iter().copied().filter_map(move |i| cell(t, i, c).text().and_then(TextValue::text).map(|s| s.as_str()));
        widget_core::fit::sample_widest(named(cols.name).chain(named(cols.opp_name)), sample, st.name_font, cx).max(flag_width)
    } else {
        sample_name_width(t, cols.name, rows, sample, st.name_font, cx, name_widths).max(flag_width)
    };
    let names_w = if widest > 0.0 { widest + st.ordered_name_pad } else { 0.0 };
    let mut split_least = None;
    let least_w = if flag_least > 0.0 { flag_least + st.ordered_name_pad } else { 0.0 };
    let wanted = |room: f32| {
        if spec.require_names {
            let plot = f32::midpoint(named_keep(room), keep);
            names_w.min((room - plot).max(0.0)).max(header.ceil())
        } else if flag_names && (flags_alone || !cx.names || names_w <= 0.0 || least_w.ceil() > room - named_keep(room)) {
            0.0
        } else if flag_names {
            names_w.min((room - named_keep(room)).floor().max(least_w.ceil())).max(header.ceil())
        } else {
            names_w.max(header.ceil())
        }
    };
    match spec.form {
        Form::Net => {
            let narrow = w < st.columns_below;
            g.short = w < st.short_below;
            g.gap = st.net_gap;
            let pair = cols.inflow.is_some_and(|c| rows.iter().copied().any(|i| !matches!(t.cell(i, c), Cell::Empty)));
            g.show_pair = !narrow && pair;
            g.show_readout = true;
            let column = if narrow { st.net_column_narrow } else { st.net_column };
            g.forms = column_forms(t, cols, rows, g.short);
            let fits = |c: Option<usize>| column.max(drawn_width(&g, t, c, rows, TypeRole::Data, cx).ceil());
            let (value, pair) = (fits(cols.value), fits(cols.inflow).max(fits(cols.outflow)));
            g.readout_w = value.max(readout_width(t, cols, rows, cx).ceil());
            g.pair_w = if g.show_pair { pair + st.net_gap + pair } else { 0.0 };
            g.pair_x = right - g.pair_w;
            g.readout_x = g.pair_x - if g.show_pair { st.net_gap } else { 0.0 } - g.readout_w;
            let avail = (g.readout_x - st.net_gap - name_x - st.name_gap).max(0.0);
            g.name_w = label_beside(avail, wanted(avail), keep);
            g.plot_left = after_name(g.name_w, st.name_gap);
            g.plot_right = (g.readout_x - st.net_gap).max(g.plot_left);
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
        Form::Shares => {
            let narrow = w < st.share_narrow_below;
            g.short = narrow;
            let readout_room = (right - name_x - st.name_gap - st.name_gap - keep).min(ratio(st.readout_max_ratio)).floor();
            g.forms = column_forms(t, cols, rows, g.short);
            g.share_detail = cols.note.is_some() && any_readout && body.width() < cx.styles.frame.compact_width;
            let readout_w = match (g.share_detail, any_readout) {
                (true, _) => None,
                (_, true) => Some(said_width(t, cols, rows, readout_room, cx).ceil().min(readout_room)),
                (_, false) => Some(drawn_width(&g, t, cols.whole, rows, st.share_total_font, cx).ceil().max(st.share_total_min)),
            };
            let fit = |readout_w: Option<f32>| {
                let plot_end = readout_w.map_or(right, |w| right - w - st.name_gap);
                let room = (plot_end - name_x - st.name_gap).max(0.0);
                let name_w = label_beside(room, wanted(room), keep);
                (readout_w, plot_end, name_w, after_name(name_w, st.name_gap), name_w < wanted(room))
            };
            let (readout_w, plot_end, name_w, plot_left, _) = match fit(readout_w) {
                (Some(_), plot_end, _, plot_left, cut) if cut || plot_left + keep > plot_end => fit(None),
                laid => laid,
            };
            g.show_readout = readout_w.is_some();
            g.readout_w = readout_w.unwrap_or(0.0);
            g.readout_x = right - g.readout_w;
            g.name_w = name_w;
            g.plot_left = plot_left;
            g.plot_right = plot_end.max(g.plot_left + st.min_plot);
        }
        Form::Stacked => {
            let labels = cols.name.is_some_and(|c| rows.iter().copied().any(|i| !matches!(t.cell(i, c), Cell::Empty)));
            g.show_readout = w >= st.stacked_readout_min_width && any_readout;
            g.forms = column_forms(t, cols, rows, g.short);
            g.readout_w = if g.show_readout {
                let whole_w = drawn_width(&g, t, cols.whole, rows, st.share_total_font, cx);
                st.stacked_readout.max(readout_width(t, cols, rows, cx).max(whole_w).ceil())
            } else {
                0.0
            };
            g.readout_x = right - g.readout_w;
            let plot_end = g.readout_x - if g.show_readout { st.name_gap } else { 0.0 };
            if labels {
                let avail = (plot_end - name_x - st.name_gap).max(0.0);
                g.name_w = label_beside(avail, wanted(avail), keep);
            } else {
                g.name_w = 0.0;
            }
            g.plot_left = after_name(g.name_w, st.name_gap);
            g.plot_right = plot_end.max(g.plot_left + st.min_plot);
        }
        Form::Split => {
            let narrow = w < st.split_narrow_below;
            let half = f32::midpoint(st.centre_gap, 0.0).round();
            let figures = sample_value_width(t, cols.value, rows, sample, false, st.value_font, cx).max(sample_value_width(t, cols.opp_value, rows, sample, false, st.value_font, cx));
            let val = (if narrow { st.split_value_narrow } else { st.split_value }).max((st.split_value_inset + figures + st.split_gap - half).ceil());
            let room = (g.centre - half - val - name_x - st.split_gap).max(0.0);
            let side = label_beside(room, wanted(room), keep.min(f32::midpoint(room, 0.0)));
            let want = |c: Option<usize>| {
                let named = rows.iter().copied().filter(|&i| !is_section(t, cols, i)).filter_map(|i| cell(t, i, c).text().and_then(TextValue::text).map(|s| s.as_str()));
                let widest = widget_core::fit::sample_widest(named, sample, st.name_font, cx);
                if widest > 0.0 { (widest + st.ordered_name_pad).ceil() } else { 0.0 }
            };
            let (mut l, mut r) = (side, side);
            if side > 0.0 {
                let (lw, rw) = (want(cols.name), want(cols.opp_name));
                (l, r) = (lw.min(side), rw.min(side));
                let spare = side + side - l - r;
                if lw > l {
                    l += (lw - l).min(spare);
                } else if rw > r {
                    r += (rw - r).min(spare);
                }
            }
            let least = |name: Option<usize>, art: Option<usize>| {
                let flagged: Vec<String> = rows.iter().copied().filter(|&i| !is_section(t, cols, i) && cell(t, i, art).art().is_some_and(Art::is_flag)).filter_map(|i| cell(t, i, name).text().map(|text| name_of(text).drawn)).collect();
                cx.least_widest(&flagged, st.name_font)
            };
            split_least = Some((least(cols.name, cols.art), least(cols.opp_name, cols.opp_art)));
            let plot = (room - f32::midpoint(l, r)).max(0.0);
            g.name_w = l;
            g.plot_left = after_name(l, st.split_gap);
            g.plot_right = g.plot_left + plot;
            g.centre = g.plot_right + val + half;
            g.gutter_left = val;
            g.gutter_right = val;
            g.right_plot_left = g.centre + half + val;
            g.right_plot_right = g.right_plot_left + plot;
            g.right_name_w = r;
            g.right_name_x = g.right_plot_right + if r > 0.0 { st.split_gap } else { 0.0 };
        }
        Form::StackedPair => {
            let narrow = w < st.stacked_pair_narrow_below;
            g.show_readout = any_readout;
            g.readout_w = if g.show_readout { if narrow { st.stacked_pair_readout_narrow } else { st.stacked_pair_readout } } else { 0.0 };
            g.readout_x = right - g.readout_w;
            let plot_end = g.readout_x - if g.show_readout { st.net_gap } else { 0.0 };
            let avail = (plot_end - name_x - st.name_gap).max(0.0);
            g.name_w = label_beside(avail, wanted(avail), keep);
            g.plot_left = after_name(g.name_w, st.name_gap);
            g.plot_right = plot_end.max(g.plot_left + st.min_plot);
        }
        Form::Paired => {
            let narrow = w < st.columns_below;
            g.short = w < st.short_below;
            g.gap = if g.short { st.paired_gap_short } else { st.paired_gap };
            let column = if g.short {
                st.paired_value_short
            } else if narrow {
                st.paired_value_narrow
            } else {
                st.paired_value
            };
            let value_slot = |col| {
                let measured = sample_value_width(t, col, rows, sample, g.short, st.value_font, cx).ceil();
                if w < cx.styles.frame.compact_width { measured.max(cx.text.width("–", &cx.ty(st.value_font)).ceil()) + st.readout_pad } else { measured.max(column) }
            };
            g.gutter_left = value_slot(cols.left);
            g.gutter_right = value_slot(cols.right);
            let least_plot = st.min_bar + st.min_bar + g.gap + g.gap;
            let room = |ratio_w: f32, pair: bool| {
                let end = if ratio_w > 0.0 { right - ratio_w - g.gap } else { right };
                (end - name_x - g.gap - g.gap - g.gap - if pair { g.gutter_left + g.gutter_right } else { 0.0 }).max(0.0)
            };
            let widths = spec.ratio.map(|(_, decimals)| {
                let head = |label: &str| cx.text.width(label, &cx.ty(st.head_font)) + cx.styles.table.sort_arrow_width;
                let drawn = st.paired_ratio.max(widest_ratio(t, cols, rows, sample, decimals, cx) + st.readout_pad);
                let named = crate::ratio::named(spec.left_header.as_deref().unwrap_or_default(), spec.right_header.as_deref().unwrap_or_default());
                [head(&named), head(crate::ratio::RATIO)].map(|w| drawn.max(w).ceil())
            });
            let names_at = |w: f32| label_beside(room(w, true), wanted(room(w, true)), least_plot.max(keep));
            let ratio = widths.and_then(|[one, word]| {
                [one, word].into_iter().find(|&w| room(w, true) >= st.paired_plot_least.max(keep) && (w <= word || names_at(w) >= names_at(word)))
            });
            g.show_readout = ratio.is_some();
            g.readout_w = ratio.unwrap_or(0.0);
            let named_beside = |ratio_w: f32, pair: bool| {
                let room = room(ratio_w, pair);
                let name_w = label_beside(room, wanted(room), least_plot.max(keep));
                (name_w, room - name_w)
            };
            let ((paired_names, paired_plot), (names, _)) = (named_beside(g.readout_w, true), named_beside(g.readout_w, false));
            let enough_names = paired_names >= cx.styles.table.slim_width;
            g.show_pair = (flag_names && paired_plot >= least_plot) || (paired_plot >= st.paired_plot_least && (flag_names || paired_names >= names)) || (paired_plot >= keep && enough_names);
            g.readout_x = right - g.readout_w;
            let end = if g.show_readout { g.readout_x - g.gap } else { right };
            if !g.show_pair {
                g.gutter_left = 0.0;
                g.gutter_right = 0.0;
            }
            g.pair_x = end - g.gutter_right;
            let room = (g.pair_x - g.gap - name_x - g.gap - g.gutter_left - g.gap).max(0.0);
            g.name_w = label_beside(room, wanted(room), least_plot.max(keep));
            g.plot_left = after_name(g.name_w, g.gap) + g.gutter_left + g.gap;
            g.plot_right = (g.pair_x - g.gap).max(g.plot_left + least_plot);
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
        Form::Race => {
            if any_readout && w >= st.readout_narrow_below {
                g.show_readout = true;
                let cap = st.readout_max.min(ratio(st.readout_max_ratio));
                g.readout_w = clamp(readout_width(t, cols, rows, cx).ceil(), st.readout_min, cap);
                g.readout_x = right - g.readout_w;
                let end = g.readout_x - st.name_gap;
                let room = (end - name_x - st.name_gap).max(0.0);
                g.name_w = label_beside(room, wanted(room), keep);
                g.plot_left = after_name(g.name_w, st.name_gap);
                g.plot_right = end.max(g.plot_left);
            } else {
                let reach = race_reach(t, cols, rows, &spec.axis_format, cx);
                let gutter = |short: bool| (st.value_gap + widest_value(t, cols.value, rows, short, st.value_font, cx).max(reach_width(reach, t, cols, short, cx))).ceil();
                let room = |gutter: f32| (right - gutter - st.name_gap - name_x).max(0.0);
                let spare = room(gutter(false)) - wanted(room(gutter(false))) - keep;
                g.short = if was_short == Some(true) { spare < gutter(false) - gutter(true) } else { spare < 0.0 };
                g.gutter_right = gutter(g.short);
                g.name_w = label_beside(room(g.gutter_right), wanted(room(g.gutter_right)), keep);
                g.plot_left = after_name(g.name_w, st.name_gap);
                g.plot_right = (right - g.gutter_right).max(g.plot_left);
            }
            g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
        }
    }
    if reading && !matches!(spec.form, Form::Split | Form::Shares) {
        held_to_reading_width(&mut g, st.track_max_width);
    }
    g.names = FlagSet::all(cx.names && !flags_alone && split_least.map_or(flag_least <= g.name_w, |(left, right)| left <= g.name_w && right <= g.right_name_w));
    if !matches!(spec.form, Form::Net | Form::Shares | Form::Stacked) {
        g.forms = column_forms(t, cols, rows, g.short);
    }
    g.tips = !reading;
    g
}

fn first_fit<'l>(labels: &[&'l str], fits: impl Fn(&str, bool) -> bool) -> (Option<&'l str>, bool) {
    [true, false].into_iter().find_map(|swatch| labels.iter().copied().find(|l| fits(l, swatch)).map(|l| (Some(l), swatch))).unwrap_or((None, true))
}

fn fills(form: Form, state: &BarsState) -> bool {
    state.expanded && form != Form::Net
}

fn held_to_reading_width(g: &mut Geo, most: f32) {
    let excess = (g.plot_right - g.plot_left - most).floor();
    if excess <= 0.0 {
        return;
    }
    g.plot_right -= excess;
    g.centre = f32::midpoint(g.plot_left, g.plot_right).round();
    g.pair_x -= excess;
    g.readout_x -= excess;
    g.right -= excess;
    g.held = excess;
}

fn whole_ticks(format: &Format) -> bool {
    matches!(format, Format::Integer) || matches!(format, Format::Number(n) if n.decimals == 0)
}

fn race_reach(t: &Table, cols: &Cols, rows: &[usize], axis: &Format, cx: &Ctx<'_>) -> Option<Fixed> {
    let largest = [cols.value, cols.target].into_iter().flat_map(|c| rows.iter().copied().filter_map(move |i| magnitude(value_at(t, i, c)))).fold(0.0f32, f32::max);
    let whole = whole_ticks(axis);
    let count = cx.styles.time_chart.y_tick_count;
    let top = ticks(0.0, nice_ceiling(f64::from(largest), count, whole), count, whole).pop()?;
    Fixed::new(top.units, top.scale).ok()
}

fn reach_width(reach: Option<Fixed>, t: &Table, cols: &Cols, short: bool, cx: &Ctx<'_>) -> f32 {
    let (Some(reach), Some(c)) = (reach, cols.value) else { return 0.0 };
    cx.text.width(&shown_value(&Value::known(reach), &t.columns()[c].format, short).drawn, &cx.ty(cx.styles.bars.value_font))
}

fn pair_within(name: &str, role: TypeRole, room: f32, cx: &Ctx<'_>) -> Option<ShapedText> {
    let (from, to) = name.split_once(PAIR_JOIN)?;
    let style = cx.ty(role);
    if cx.text.width(name, &style) <= room {
        return None;
    }
    let words: Vec<&str> = from.split(' ').collect();
    (1..words.len()).rev().map(|kept| format!("{}\u{2026}{PAIR_JOIN}{to}", words[..kept].join(" "))).find(|text| cx.text.width(text, &style) <= room).map(|text| cx.shape(&text, role, None))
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
    said: widget_core::tooltip::Seen,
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

    fn stacked(&mut self, x: impl Fn(&ShapedText) -> f32, lines: Vec<ShapedText>, line: f32, ink: Color) {
        let top = self.mid - f32::midpoint(line * lines.len() as f32, 0.0);
        for (i, text) in lines.into_iter().enumerate() {
            let y = baseline(top + line * i as f32, line, &text);
            self.marks.push(Mark::Text { axis: None, origin: Tween::from(Point::new(x(&text).round(), y)), text, ink });
        }
    }

    fn plain(&mut self, x: f32, text: ShapedText, ink: Color) {
        let y = baseline(0.0, self.height, &text);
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

    fn readout(&mut self, said: &Said<'_>, g: &Geo) {
        let cx = self.cx;
        let st = &cx.styles.bars;
        let mut x = g.readout_x + g.readout_w;
        let ink = |f: &Formatted, own: Color| if f.look.is_missing() { cx.ink(st.missing_ink) } else { own };
        if let Some(s) = said.shortfall.map(text_of) {
            let shaped = cx.shape(&s.drawn, TypeRole::Data, None);
            x -= shaped.width;
            self.plain(x, shaped, ink(&s, cx.ink(st.negative_ink)));
            x -= st.readout_shortfall_gap;
        }
        if let Some(n) = said.note.map(text_of) {
            let shaped = cx.shape(&n.drawn, TypeRole::Body, None);
            x -= shaped.width;
            self.plain(x, shaped, ink(&n, cx.ink(st.secondary_ink)));
            x -= st.readout_part_gap;
        }
        if let Some(p) = said.primary.map(text_of) {
            let shaped = cx.shape(&p.drawn, TypeRole::Data, Some((x - g.readout_x).max(0.0)));
            let w = shaped.width;
            self.text(None, Tween::from((x - w).round()), shaped, ink(&p, cx.ink(st.primary_ink)), (x - w, x));
        }
    }

    fn side_readout(&mut self, said: &Said<'_>, g: &Geo, role: TypeRole, own: Color) {
        let Some(p) = said.primary.map(text_of) else { return };
        let cx = self.cx;
        let st = &cx.styles.bars;
        let shaped = cx.fit_joined(&p.drawn, role, g.readout_w.max(0.0));
        let x = g.readout_x;
        let w = shaped.width;
        let ink = if p.look.is_missing() { cx.ink(st.missing_ink) } else { own };
        self.text(None, Tween::from(x.round()), shaped, ink, (x, x + w));
        self.shows_as(Field::Readout, said.shown());
    }

    fn missing(&mut self, slot: Rect, label: &Formatted, right: bool) {
        let stub = missing_stub(slot, label, right, self.cx);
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
    (i, slot, last): (usize, usize, bool),
    (top, height): (f32, f32),
    body: Rect,
    g: &Geo,
    axes: &[AxisPlace],
    bar_h: f32,
    (state, before): (&BarsState, &Before),
    cx: &Ctx<'_>,
    earlier: Option<Placed>,
) -> Placed {
    let st = &cx.styles.bars;
    let spec = &model.spec.0;
    let t = &model.rows;
    let key = t.rows()[i].key.clone();
    let main_h = if g.share_detail { (height - st.row_height).max(0.0) } else { height };
    let mid = f32::midpoint(main_h, 0.0);
    let mut r = Row { cx, height: main_h, mid, marks: Vec::new(), labels: Vec::new(), areas: Vec::new(), entering: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let band = Rect::new(body.x0, 0.0, body.x1, height);

    if is_section(t, cols, i) {
        let label = cell(t, i, cols.section).text().map(name_of).map(|f| f.drawn).unwrap_or_default();
        let mut x = g.left;
        let art = cell(t, i, cols.art).art();
        let heading = state.expanded && art.is_some();
        if let Some(art) = art {
            let edge = if heading { cx.styles.table.media_art_w } else { st.net_art_size }.min(height);
            let rect = Rect::from_size(x, f32::midpoint(height, -edge).round(), edge, edge);
            r.marks.push(Mark::Art { rect, art: art.clone(), alone: false });
            x = rect.x1 + st.flag_gap;
        }
        let font = if heading { TypeRole::Title } else { TypeRole::LabelStrong };
        let text = cx.shape(&label, font, Some((g.right - x).max(0.0)));
        let start = x + text.width + st.flag_gap + st.flag_gap;
        if heading && start < g.right {
            let y = f32::midpoint(height, 0.0).round();
            r.marks.push(Mark::Rule { rect: Rect::new(start, y, g.right, y + cx.hairline()), role: cx.styles.table.divider });
        }
        r.plain(x, text, cx.ink(st.primary_ink));
        let ids = Ids::of(&key);
        let spoken = Spoken { name: label, printed: String::new(), spoken: String::new() };
        return Placed { index: i, slot, last, key, top, height, held: false, marks: r.marks, labels: Vec::new(), areas: Vec::new(), entering: Vec::new(), spoken, section: true, axes: 0, head: 0, name_missing: false, art: None, opp_art: None, ids, head_stamp: Stamp::fresh(), stamp: Stamp::fresh(), selected: None, lit: None, said: widget_core::tooltip::Seen::new(), printed: widget_core::tooltip::Seen::new() };
    }

    let ink = cx.ink(st.primary_ink);
    let (light_ink, dark_ink) = (cx.ink(ColourRole::FillInkLight), cx.ink(ColourRole::FillInkDark));
    let muted = cx.ink(st.secondary_ink);
    let colour = cols.row_paint(t, i, false, Paint::Role(st.other_part_mark)).map_or_else(|| cx.ink(st.missing_mark), |p| p.resolve(cx.tokens));
    let (head_stamp, name_missing, spoken_name, art_unshown) = match earlier {
        Some(p) => {
            r.marks = p.marks;
            r.marks.truncate(p.head);
            (p.head_stamp, p.name_missing, p.spoken.name, p.art)
        }
        None => {
            let focused = state.list.keyboard && state.list.focus.as_ref().is_some_and(|f| f.row() == Some(&key));
            if focused {
                r.marks.push(Mark::Focus { rect: band });
            }
            if st.show_row_rules && matches!(spec.form, Form::Net | Form::Paired) && !last {
                r.marks.push(Mark::Rule { rect: Rect::new(g.left, height - cx.hairline(), g.right, height), role: st.row_rule });
            }
            if crate::family::act(model, cols, i, cx).is_some() {
                let (cue, ink) = widget_core::paint::drill_cue(cx);
                r.plain(g.right + widget_core::paint::drill_cue_width(cx) - cue.width, cue, ink);
            }
            let who_name = cell(t, i, cols.name).text().map(|n| widget_core::format::name_or_tag(name_of(n), alt_of(t, cols, i)));
            let name_missing = who_name.as_ref().is_some_and(|n| n.look.is_missing());
            if let Some(said) = crate::facts::ranked(t, cols, i) {
                let text = cx.shape(&said, st.rank_font, None);
                r.plain(g.rank_x, text, cx.ink(st.rank_ink));
                r.shows_as(Field::Rank, Shown::Exact);
            } else if spec.ranks && spec.unranked.is_some() {
                if g.ranked {
                    let text = cx.shape(widget_core::missing::BLANK_VALUE, st.rank_font, None);
                    r.plain(g.rank_x, text, cx.ink(st.rank_ink));
                }
                r.shows_as(Field::Rank, Shown::Withheld);
            }
            let mut art_unshown = None;
            if let Some(a) = cell(t, i, cols.art).art() {
                let (aw, ah) = if spec.form == Form::Net { (st.net_art_size, st.net_art_size) } else { (st.flag_w, st.flag_h) };
                let fr = Rect::from_size(g.media_x, (mid - f32::midpoint(ah, 0.0)).round(), aw, ah);
                r.marks.push(Mark::Art { rect: fr, art: a.clone(), alone: g.name_w <= 0.0 || a.is_flag() && !g.names.named() });
                art_unshown = widget_core::art::unshown(a, cx);
                if art_unshown.is_some() {
                    r.shows_as(Field::Art, Shown::Missing);
                }
            }
            if spec.form == Form::Race
                && let Some(b) = cell(t, i, cols.opp_art).art()
            {
                let arrow = cx.shape(PAIRED, st.name_font, None);
                let ax = g.media_x + st.flag_w + st.pair_gap;
                let fr = Rect::from_size(ax + arrow.width + st.pair_gap, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                r.plain(ax, arrow, muted);
                r.marks.push(Mark::Art { rect: fr, art: b.clone(), alone: g.name_w <= 0.0 || b.is_flag() && !g.names.named() });
            }
            let spoken_name = match who_name {
                Some(f) => {
                    let flag = !spec.require_names && cell(t, i, cols.art).art().is_some_and(Art::is_flag);
                    let line = cx.ty(st.name_font).line_height;
                    let lines = match pair_within(&f.drawn, st.name_font, g.name_w, cx).filter(|_| flag && g.names.named()) {
                        Some(pair) => vec![pair],
                        None if g.name_w > 0.0 => cx.wrap_beside(&f.drawn, st.name_font, g.name_w, (main_h / line).floor() as usize, flag, g.names),
                        None => Vec::new(),
                    };
                    if !lines.is_empty() {
                        r.stacked(|_| g.name_x, lines, line, if name_missing { muted } else { ink });
                        r.shows(Field::Name, f.look);
                    } else if g.name_w > 0.0 {
                        let shaped = if flag { cx.fit_beside(&f.drawn, st.name_font, g.name_w, true, g.names) } else { Some(cx.fit_words(&f.drawn, st.name_font, g.name_w).unwrap_or_else(|| cx.fit_label(&f.drawn, st.name_font, g.name_w))) };
                        if let Some(shaped) = shaped {
                            r.plain(g.name_x, shaped, if name_missing { muted } else { ink });
                            r.shows(Field::Name, f.look);
                        }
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
    let radius = cx.radius(st.bar_radius).min(bar_h * st.bar_radius_cap_ratio);
    let value_style = st.value_font;
    let tab = &cx.styles.table;
    let piece = |p: &Part<'_>, fraction: Option<f64>| Piece { key: p.key.clone(), paint: p.paint, fraction };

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
                if spec.tracks {
                    r.marks.push(Mark::Bar { axis: 0, rect: Tween::from(Rect::new(0.0, by, a.target, by + bar_h)), colour: cx.ink(st.track_ground), corners: Corners::ROUND, radius, sign: Sign::Any });
                }
                if !parts.is_empty() && facts.withheld.is_none() {
                    let of = |total: f64| move |p: &Part<'_>| p.count.amount().map(|m| if total > 0.0 { (m.max(0.0) / total).clamp(0.0, 1.0) } else { 0.0 });
                    let pieces: Vec<Piece> = parts.iter().map(|p| piece(p, of(now)(p))).collect();
                    let ends: Option<Vec<Piece>> = next.filter(|n| n.0.amount().is_some()).map(|n| n.2.iter().map(|p| piece(p, of(then)(p))).collect());
                    let (spans, end, unread) = spans(&pieces, len(now), ends.as_deref().map(|e| (e, len(then))), f64::from(a.data(st.min_bar + st.segment_gap)));
                    let ends_at = (len(now), if ends.is_some() { len(then) } else { len(now) });
                    let rest = (unread || value.value().reason().is_some()) && (end.0 < ends_at.0 || end.1 < ends_at.1);
                    let gap = f64::from(a.data(st.segment_gap));
                    let count = spans.len();
                    let drawn: Vec<Drawn> = spans.iter().filter_map(|s| s.index.map(|k| (parts[k].key.clone(), s.rect(by, bar_h, 0.0).from, s.paint.map_or(colour, |p| p.resolve(cx.tokens))))).collect();
                    let (drilled, leaving) = drills(before, &key, &drawn, a.origin);
                    leave(&mut r, &key, leaving, radius);
                    for (k, s) in spans.iter().enumerate() {
                        let last = k + 1 == count && !rest;
                        let colour = s.paint.map_or(colour, |p| p.resolve(cx.tokens));
                        let rect = s.rect(by, bar_h, if last { 0.0 } else { gap });
                        let corners = if last { Corners::ROUND_RIGHT } else { Corners::SQUARE };
                        r.marks.push(Mark::Own(s.index.map(|k| BarTarget::Part(key.clone(), parts[k].key.clone()))));
                        if let Some(d) = s.index.and_then(|k| drilled.get(&parts[k].key)) {
                            r.marks.push(Mark::From(*d));
                        }
                        let pattern = s.index.map(|k| cols.part_pattern(spec, &parts[k].key)).unwrap_or_default();
                        if pattern == Pattern::Hatched {
                            r.marks.push(Mark::Hatched { axis: 0, rect, hatch: widget_core::paint::hatch_in(cx, colour, radius) });
                        } else {
                            r.marks.push(Mark::Bar { axis: 0, rect, colour, corners, radius, sign: Sign::Any });
                            if pattern == Pattern::Striped {
                                r.marks.push(Mark::Hatched { axis: 0, rect, hatch: widget_core::paint::stripes(cx, radius) });
                            }
                        }
                        r.marks.push(Mark::Own(None));
                        if let Some(p) = s.index.map(|k| &parts[k]) {
                            r.shows(Field::Part(p.key.clone()), p.count.text().look);
                        }
                    }
                    if rest {
                        let rest = Tween::new(Rect::new(end.0 as f32, by, ends_at.0 as f32, by + bar_h), Rect::new(end.1 as f32, by, ends_at.1.max(end.1) as f32, by + bar_h));
                        r.marks.push(Mark::Hatched { axis: 0, rect: rest, hatch: widget_core::paint::hatch_in(cx, cx.ink(st.missing_mark), radius) });
                        for p in parts.iter().filter(|p| p.count.amount().is_none()) {
                            r.shows(Field::Part(p.key.clone()), p.count.text().look);
                        }
                    }
                } else {
                    let rect = Tween::new(Rect::new(0.0, by, len(now) as f32, by + bar_h), Rect::new(0.0, by, len(then) as f32, by + bar_h));
                    if spec.ranks {
                        r.marks.push(Mark::Own(Some(BarTarget::Row(key.clone()))));
                    }
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: bar_colour, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                    if spec.ranks {
                        r.marks.push(Mark::Own(None));
                    }
                    if facts.withheld.is_some() {
                        r.shows_as(Field::Composition, Shown::Withheld);
                    }
                    if facts.unsplit.is_some() {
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
                        r.marks.push(Mark::Bar { axis: 0, rect: opening, colour: cx.ink(st.need_tint).with_alpha(st.need_fill_opacity), corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                        r.marks.push(Mark::Outline { axis: 0, rect: opening, colour: cx.ink(st.negative_mark), width: st.paired_outline, radius, corners: Corners::ROUND_RIGHT });
                        r.marks.push(Mark::Tick { axis: 0, x, y0: by + radius, y1: by + bar_h - radius, width: st.target_tick, colour: cx.ink(st.negative_mark) });
                        if let Some(s) = shortfall {
                            r.shows(Field::Shortfall, s.text().look);
                        }
                    } else {
                        r.marks.push(Mark::Tick { axis: 0, x, y0: by - st.target_overhang, y1: by + bar_h + st.target_overhang, width: st.target_tick, colour: ink });
                    }
                    r.shows(Field::Target, need.text().look);
                    end = Tween::new(end.from.max(x.from), end.to.max(x.to));
                }
                if g.show_readout && facts.readout.joined().is_some() {
                    r.readout(&facts.readout, g);
                    r.shows_as(Field::Readout, facts.readout.shown());
                } else {
                    let drawn = g.figure(value.value(), value.format()).drawn;
                    let text = cx.shape(&drawn, value_style, None);
                    let label_w = text.width;
                    let end_px = a.px(end.from);
                    let fits_outside = end_px + st.value_gap + label_w <= g.right;
                    let fits_inside = end_px - g.plot_left >= label_w + st.value_inside_pad + st.value_inside_pad;
                    let put_outside = match st.value_placement {
                        scene_style::BarsValuePlacement::Auto => fits_outside || !fits_inside,
                        scene_style::BarsValuePlacement::Outside => true,
                        scene_style::BarsValuePlacement::Inside => !fits_inside,
                    };
                    let lead = if f.look == Look::Zero { muted } else { ink };
                    if put_outside {
                        let shifted = widget_core::ctx::shifted(text, st.value_gap);
                        let x0 = end_px + st.value_gap;
                        r.text(Some(0), end, shifted, lead, (x0, x0 + label_w));
                    } else {
                        let on = if in_shortage { ink } else { readable_on(bar_colour, light_ink, dark_ink) };
                        let shifted = widget_core::ctx::shifted(text, -(label_w + st.value_inside_pad));
                        let x1 = end_px - st.value_inside_pad;
                        r.text(Some(0), end, shifted, on, (x1 - label_w, x1));
                    }
                }
                r.shows(Field::Value, f.look);
            }
            r.areas.push((BarTarget::Row(key.clone()), band));
        }
        Shape::Shares { whole, parts } => {
            let wf = whole.text();
            let percents = whole_percents(parts);
            if g.share_detail {
                let leaders = if facts.withheld.is_none() && facts.unsplit.is_none() {
                    leading_shares(parts, percents.as_deref(), g.right - g.name_x, cx)
                } else {
                    None
                };
                let summary = leaders.or_else(|| facts.readout.primary.map(|s| text_of(s).drawn));
                if let Some(summary) = summary {
                    let text = cx.fit_label(&summary, TypeRole::Label, (g.right - g.name_x).max(0.0));
                    r.label(None, Tween::from(g.name_x), f32::midpoint(height, 0.0), text, muted, (g.name_x, g.right));
                }
            }
            let by = r.bar_y(bar_h);
            let plot = Rect::new(g.plot_left, by, g.plot_right, by + bar_h);
            let full = axes[0].target;
            r.areas.push((BarTarget::Row(key.clone()), band));
            let wn = whole.amount().filter(|w| *w > 0.0);
            let nothing = !wf.look.is_missing() && wn.is_none();
            let mut tip = None;
            if wf.look.is_missing() || facts.withheld.is_some() || facts.unsplit.is_some() {
                let signed = !wf.look.is_missing();
                let words = match facts.withheld.as_ref().or(facts.unsplit.as_ref()) {
                    Some(reason) if !signed => formatted(&Value::NotApplicable(reason.clone()), &Format::Integer),
                    _ => wf.clone(),
                };
                if !nothing {
                    r.marks.push(Mark::Bar { axis: 0, rect: Tween::from(Rect::new(0.0, by, full, by + bar_h)), colour: cx.ink(st.track_ground), corners: Corners::ROUND, radius, sign: Sign::Any });
                }
                if signed || !g.show_readout || facts.readout.primary.is_none() {
                    let shaped = cx.shape(&words.drawn, TypeRole::Label, Some(plot.width()));
                    let x = plot.centre().x - f32::midpoint(shaped.width, 0.0);
                    r.plain(x, shaped, if signed { ink } else { cx.ink(st.missing_ink) });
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
                r.shows(Field::Whole, wf.look);
                if !g.show_readout && !g.share_detail {
                    let none = cx.shape(&wf.drawn, st.share_total_font, Some(plot.width()));
                    r.plain(plot.x0 + st.name_gap, none, muted);
                }
            } else {
                let a = axes[0];
                let pieces: Vec<Piece> = parts.iter().map(|p| piece(p, p.share.as_ref().and_then(Share::fraction))).collect();
                let (next_parts, next_whole) = later.as_ref().filter(|_| split_next).and_then(|n| match &n.shape {
                    Shape::Shares { parts, whole } => Some((Some(parts), whole.amount())),
                    _ => None,
                }).unwrap_or((None, None));
                let len_now = if spec.counts { wn.unwrap_or(0.0) } else { 1.0 };
                let len_next = if spec.counts { next_whole.filter(|_| next_parts.is_some()).unwrap_or(len_now) } else { 1.0 };
                tip = (spec.counts && g.tips).then_some(Tween::new(len_now as f32, len_next as f32));
                let ends: Option<Vec<Piece>> = next_parts.map(|parts| parts.iter().map(|p| piece(p, p.share.as_ref().and_then(Share::fraction))).collect());
                let (spans, end, unread) = spans(&pieces, len_now, ends.as_deref().map(|e| (e, len_next)), f64::from(a.data(st.min_bar + st.segment_gap)));
                let rest = (unread || whole.value().reason().is_some()) && (end.0 < len_now || end.1 < len_next);
                let gap = f64::from(a.data(st.segment_gap));
                let count = spans.len();
                let drawn: Vec<Drawn> = spans.iter().filter_map(|s| s.index.map(|k| (parts[k].key.clone(), s.rect(by, bar_h, 0.0).from, s.paint.map_or(colour, |p| p.resolve(cx.tokens))))).collect();
                let (drilled, leaving) = drills(before, &key, &drawn, a.origin);
                leave(&mut r, &key, leaving, radius);
                for (k, s) in spans.iter().enumerate() {
                    let (first, last) = (k == 0, k + 1 == count && !rest);
                    let pc = s.paint.map_or(colour, |p| p.resolve(cx.tokens));
                    let pc = if !spec.counts && spec.readout_header.is_some() && count == 1 && !rest {
                        widget_core::ctx::mix(pc, cx.ink(st.track_ground), st.single_share_track_opacity)
                    } else {
                        pc
                    };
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
                    if let Some(d) = drilled.get(&p.key) {
                        r.marks.push(Mark::From(*d));
                    }
                    let pattern = cols.part_pattern(spec, &p.key);
                    if pattern == Pattern::Hatched {
                        r.marks.push(Mark::Hatched { axis: 0, rect, hatch: widget_core::paint::hatch_in(cx, pc, radius) });
                    } else {
                        r.marks.push(Mark::Bar { axis: 0, rect, colour: pc, corners, radius, sign: Sign::Any });
                    }
                    let (x0, x1) = (s.from.0 as f32, s.from.1 as f32);
                    let px = a.px(x1) - a.px(x0) - st.segment_gap;
                    let label = p.share.as_ref().filter(|_| !g.share_detail && spec.segment_labels && px >= st.segment_label_min).and_then(|share| {
                        let said = percents.as_ref().and_then(|whole| s.index.and_then(|k| whole.get(k))).map_or_else(|| share.text().drawn.clone(), widget_core::format::percent_text);
                        let shaped = cx.shape(&said, st.segment_label_font, None);
                        (shaped.width <= px - st.segment_label_pad - st.segment_label_pad).then_some(shaped)
                    });
                    let middle = Tween::new(f64::midpoint(s.from.0, s.from.1) as f32, f64::midpoint(s.to.0, s.to.1) as f32);
                    if pattern == Pattern::Striped {
                        let stripes = |rect: Tween<Rect>| Mark::Hatched { axis: 0, rect, hatch: widget_core::paint::stripes(cx, radius) };
                        match &label {
                            Some(shaped) => {
                                let per_px = if a.px(x1) > a.px(x0) { (x1 - x0) / (a.px(x1) - a.px(x0)) } else { 0.0 };
                                let half = (f32::midpoint(shaped.width, 0.0) + st.segment_label_pad) * per_px;
                                let left = |r: Rect, m: f32| Rect::new(r.x0, r.y0, (m - half).clamp(r.x0, r.x1), r.y1);
                                let right = |r: Rect, m: f32| Rect::new((m + half).clamp(r.x0, r.x1), r.y0, r.x1, r.y1);
                                r.marks.push(stripes(Tween::new(left(rect.from, middle.from), left(rect.to, middle.to))));
                                r.marks.push(stripes(Tween::new(right(rect.from, middle.from), right(rect.to, middle.to))));
                            }
                            None => r.marks.push(stripes(rect)),
                        }
                    }
                    if let Some(share) = &p.share {
                        let st_ = share.text();
                        if let Some(shaped) = label {
                            r.said.shows(crate::facts::fact(crate::facts::SHARE).part(p.key.clone()), st_.drawn.clone());
                            let label_ink = readable_on(pc, light_ink, dark_ink);
                            let w = shaped.width;
                            let shifted = widget_core::ctx::shifted(shaped, -f32::midpoint(w, 0.0));
                            let x0 = f32::midpoint(a.px(x0), a.px(x1)) - f32::midpoint(w, 0.0);
                            r.text(Some(0), middle, shifted, label_ink, (x0, x0 + w));
                        }
                        r.shows(Field::Share(p.key.clone()), st_.look);
                    }
                    r.marks.push(Mark::Own(None));
                }
                if rest {
                    let rest = Tween::new(Rect::new(end.0 as f32, by, len_now as f32, by + bar_h), Rect::new(end.1 as f32, by, len_next as f32, by + bar_h));
                    r.marks.push(Mark::Hatched { axis: 0, rect: rest, hatch: widget_core::paint::hatch_in(cx, cx.ink(st.missing_mark), radius) });
                    for p in parts.iter().filter(|p| p.share.as_ref().and_then(Share::fraction).is_none()) {
                        r.shows(Field::Part(p.key.clone()), p.count.text().look);
                    }
                }
                r.shows(Field::Whole, wf.look);
            }
            match (g.show_readout, facts.readout.primary.is_some()) {
                (true, true) => r.side_readout(&facts.readout, g, TypeRole::Data, ink),
                (true, false) => {
                    let drawn = g.figure(whole.value(), whole.format()).drawn;
                    let shaped = cx.shape(&drawn, st.share_total_font, Some(g.readout_w.max(0.0)));
                    let total_ink = if wf.look.is_missing() { cx.ink(st.missing_ink) } else { ink };
                    match tip {
                        Some(end) => {
                            let (w, x0) = (shaped.width, axes[0].px(end.from) + st.name_gap);
                            r.text(Some(0), end, widget_core::ctx::shifted(shaped, st.name_gap), total_ink, (x0, x0 + w));
                        }
                        None => {
                            let x = g.readout_x;
                            let end = x + shaped.width;
                            r.text(None, Tween::from(x.round()), shaped, total_ink, (x, end));
                        }
                    }
                }
                (false, _) => {}
            }
        }
        Shape::Sides { left, right, ratio } => {
            let next = later.as_ref().and_then(|n| match &n.shape {
                Shape::Sides { left, right, .. } => Some((left, right)),
                _ => None,
            });
            let (lf, rf) = (left.text(), right.text());
            let l_now = left.amount().unwrap_or(0.0).max(0.0) as f32;
            let r_now = right.amount().unwrap_or(0.0).max(0.0) as f32;
            let l_later = next.and_then(|n| n.0.amount()).map_or(l_now, |v| v.max(0.0) as f32);
            let r_later = next.and_then(|n| n.1.amount()).map_or(r_now, |v| v.max(0.0) as f32);
            if spec.form == Form::Paired {
                let by = r.bar_y(bar_h);
                let value_ink = cx.ink(st.secondary_ink);
                for (side, axis, fact, now, later, paint) in [(Side::Left, 0usize, left, l_now, l_later, SWATCH_LEFT), (Side::Right, 1usize, right, r_now, r_later, SWATCH_RIGHT)] {
                    let field = if side == Side::Left { Field::Left } else { Field::Right };
                    let right_side = side == Side::Right;
                    let f = g.figure(fact.value(), fact.format());
                    let min = axes[axis].data(st.min_bar);
                    let len = |x: f32| if x > 0.0 { x.max(min) } else { 0.0 };
                    let drawn = !f.look.is_missing() && (now > 0.0 || later > 0.0);
                    if drawn {
                        let rect = Tween::new(Rect::new(0.0, by, len(now), by + bar_h), Rect::new(0.0, by, len(later), by + bar_h));
                        r.marks.push(Mark::Bar { axis, rect, colour: paint.resolve(cx.tokens), corners: if right_side { Corners::ROUND_RIGHT } else { Corners::ROUND_LEFT }, radius, sign: Sign::Any });
                    }
                    if !g.show_pair {
                        continue;
                    }
                    let reading = if f.drawn.is_empty() { "–" } else { &f.drawn };
                    let text = cx.shape(reading, value_style, None);
                    let w = text.width;
                    let lead = if f.look.is_missing() { cx.ink(st.missing_ink) } else if f.look == Look::Zero { muted } else { value_ink };
                    let end = if drawn { Tween::new(len(now), len(later)) } else { Tween::from(0.0) };
                    let tip = axes[axis].px(end.from);
                    let (x0, shifted) = if right_side { (tip + g.gap, widget_core::ctx::shifted(text, g.gap)) } else { (tip - g.gap - w, widget_core::ctx::shifted(text, -(w + g.gap))) };
                    r.text(Some(axis), end, shifted, lead, (x0, x0 + w));
                    r.shows(field, f.look);
                    if !f.look.is_missing() {
                        r.said.shows(crate::facts::fact(if right_side { crate::facts::RIGHT } else { crate::facts::LEFT }), f.drawn);
                    }
                }
                if let (true, Some((ratio, decimals))) = (g.show_readout, ratio) {
                    let said = ratio.text(*decimals);
                    let text = cx.shape(if said.is_empty() { "–" } else { &said }, RATIO_FONT, None);
                    let ink = match ratio {
                        Ratio::Unknown(_) => cx.ink(st.missing_ink),
                        Ratio::Undivided => muted,
                        Ratio::Of(_) | Ratio::Bounded(..) => ink,
                    };
                    let x = g.readout_x;
                    let end = x + text.width;
                    r.text(None, Tween::from(x.round()), text, ink, (x, end));
                    r.shows_as(Field::Ratio, if matches!(ratio, Ratio::Unknown(_)) { Shown::Missing } else { Shown::Exact });
                    if !matches!(ratio, Ratio::Unknown(_)) {
                        r.said.shows(crate::facts::fact(crate::facts::RATIO), said);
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
                            r.marks.push(Mark::Rule { rect: Rect::from_size(g.plot_left, y, tab.partial_tab_h, bar_h), role: st.missing_mark });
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
                        r.shows(field, f.look);
                    }
                }
                r.areas.push((BarTarget::Row(key.clone()), band));
                if g.show_readout {
                    r.side_readout(&facts.readout, g, TypeRole::Data, ink);
                }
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
                    let drawn = shown_value(v.value(), v.format(), false).drawn;
                    let text = cx.shape(&drawn, value_style, None);
                    let x1 = g.centre - st.split_value_inset;
                    let w = text.width;
                    r.text(None, Tween::from((x1 - w).round()), text, if lf.look == Look::Zero { muted } else { ink }, (x1 - w, x1));
                    r.shows(Field::Ours, lf.look);
                    r.said.shows(crate::facts::fact(crate::facts::OURS), drawn);
                }
                r.areas.push((BarTarget::Row(key.clone()), Rect::new(body.x0, 0.0, g.centre, height)));
            }
            if let Some((oname, v)) = theirs {
                let of = v.text();
                let oname = oname.map(name_of);
                let opaint = cols.row_paint(t, i, true, Paint::Role(st.other_part_mark)).map_or(colour, |p| p.resolve(cx.tokens));
                if of.look.is_missing() {
                    r.missing(Rect::new(g.right_plot_left, 0.0, g.right_plot_right, height), of, false);
                    r.shows(Field::Theirs, of.look);
                } else {
                    let now = v.amount().unwrap_or(0.0).max(0.0) as f32;
                    let later = next.and_then(|n| n.1).and_then(Fact::amount).map_or(now, |x| x.max(0.0) as f32);
                    let by = r.bar_y(bar_h);
                    r.marks.push(Mark::Bar { axis: 1, rect: Tween::new(Rect::new(0.0, by, now, by + bar_h), Rect::new(0.0, by, later, by + bar_h)), colour: opaint, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Any });
                    let drawn = shown_value(v.value(), v.format(), false).drawn;
                    let text = cx.shape(&drawn, value_style, None);
                    let x0 = g.centre + st.split_value_inset;
                    let w = text.width;
                    r.text(None, Tween::from(x0.round()), text, if of.look == Look::Zero { muted } else { ink }, (x0, x0 + w));
                    r.shows(Field::Theirs, of.look);
                    r.said.shows(crate::facts::fact(crate::facts::THEIRS), drawn);
                }
                let flag = cell(t, i, cols.opp_art).art().is_some_and(Art::is_flag);
                let line = cx.ty(st.name_font).line_height;
                let lines = oname.as_ref().map(|n| cx.wrap_beside(&n.drawn, st.name_font, g.right_name_w, (height / line).floor() as usize, flag, g.names)).unwrap_or_default();
                let mut named = false;
                if let Some(n) = oname.as_ref().filter(|_| !lines.is_empty()) {
                    let end = g.right_name_x + g.right_name_w;
                    r.stacked(|t| end - t.width, lines, line, if n.look.is_missing() { muted } else { ink });
                    named = true;
                } else if let Some(n) = &oname
                    && let Some(shaped) = cx.fit_beside(&n.drawn, st.name_font, g.right_name_w, flag, g.names)
                {
                    r.plain(g.right_name_x + g.right_name_w - shaped.width, shaped, if n.look.is_missing() { muted } else { ink });
                    named = true;
                }
                if let Some(a) = cell(t, i, cols.opp_art).art() {
                    let fr = Rect::from_size(g.right - g.media_w, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                    r.marks.push(Mark::Art { rect: fr, art: a.clone(), alone: !named });
                    if facts.opp_art.is_some() {
                        r.shows_as(Field::OpponentArt, Shown::Missing);
                    }
                }
                r.areas.push((BarTarget::Opponent(key.clone(), opponent.cloned()), Rect::new(g.centre, 0.0, body.x1, height)));
            }
        }
        Shape::Net { value, inflow, outflow, .. } => {
            let a = axes[0];
            let f = g.figure(value.value(), value.format());
            let (rising, falling) = if spec.balance { (cx.ink(st.surplus_mark), cx.ink(st.shortage_mark)) } else { (bar_colour, cx.ink(st.negative_mark)) };
            if f.look.is_missing() {
                r.missing(Rect::new(g.plot_left, 0.0, g.plot_right, height), &f, false);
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
                if now * later < 0.0 {
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: rising, corners: Corners::ROUND_RIGHT, radius, sign: Sign::Positive });
                    r.marks.push(Mark::Bar { axis: 0, rect, colour: falling, corners: Corners::ROUND_LEFT, radius, sign: Sign::Negative });
                } else if now != 0.0 || later != 0.0 {
                    let negative = if now != 0.0 { now < 0.0 } else { later < 0.0 };
                    let (colour, corners) = if negative { (falling, Corners::ROUND_LEFT) } else { (rising, Corners::ROUND_RIGHT) };
                    r.marks.push(Mark::Bar { axis: 0, rect, colour, corners, radius, sign: Sign::Any });
                }
            }
            let tone = match value.amount() {
                _ if f.look.is_missing() => cx.ink(st.missing_ink),
                Some(n) if n < 0.0 => cx.ink(st.negative_ink),
                Some(n) if n == 0.0 => muted,
                Some(_) if spec.balance => cx.ink(st.positive_ink),
                _ => ink,
            };
            let text = cx.shape(&f.drawn, TypeRole::Data, None);
            let x = g.readout_x.round();
            let w = text.width;
            r.text(None, Tween::from(x), text, tone, (x, x + w));
            r.shows(Field::Value, f.look);
            if g.show_pair {
                let col_w = f32::midpoint(g.pair_w - st.net_gap, 0.0);
                for (fact, x1, field, said) in [(inflow, g.pair_x + col_w, Field::Inflow, crate::facts::INFLOW), (outflow, g.pair_x + g.pair_w, Field::Outflow, crate::facts::OUTFLOW)] {
                    let Some(pf) = fact else { continue };
                    let shown = g.figure(pf.value(), pf.format());
                    let vt = cx.shape(&shown.drawn, TypeRole::Data, None);
                    let x0 = x1 - col_w;
                    let end = x0 + vt.width;
                    let ink = if shown.look.is_missing() { cx.ink(st.missing_ink) } else { muted };
                    r.text(None, Tween::from(x0.round()), vt, ink, (x0, end));
                    r.shows(field, shown.look);
                    if !shown.look.is_missing() {
                        r.said.shows(crate::facts::fact(said), shown.drawn);
                    }
                }
            }
            r.areas.push((BarTarget::Row(key.clone()), band));
        }
    }
    spoken.printed = printed(&facts, g.show_readout).join(", ");
    let printed = printed_facts(&facts, g.show_readout);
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
    let inspected = |t: &BarTarget| t.row() == Some(&key);
    if state.list.hover.as_ref().is_some_and(inspected) || (state.list.keyboard && state.list.focus.as_ref().is_some_and(inspected)) {
        for mark in &mut r.marks[head..] {
            if let Mark::Text { text, .. } = mark {
                text.number = false;
            }
        }
    }
    let axes = axes_of(&r.marks);
    let opp_art = facts.opp_art.clone();
    let selected = (spec.emphasis && spec.followed.as_ref() == Some(&key)).then_some(band);
    let lit = (selected.is_none() && state.list.hover.as_ref().is_some_and(inspected)).then_some(band);
    Placed { index: i, slot, last, key, top, height, held: false, marks: r.marks, labels: r.labels, areas: r.areas, entering: r.entering, spoken, section: false, axes, head, name_missing, art: art_unshown, opp_art, ids, head_stamp, stamp: Stamp::fresh(), selected, lit, said: r.said, printed }
}

fn leading_shares(parts: &[Part<'_>], percents: Option<&[u32]>, width: f32, cx: &Ctx<'_>) -> Option<String> {
    let mut sides: Vec<_> = parts.iter().enumerate().filter_map(|(i, p)| {
        let share = p.share.as_ref()?;
        let fraction = share.fraction()?;
        (fraction > 0.0).then_some((fraction, i, p.count.label, share))
    }).collect();
    sides.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut summary = String::new();
    for (_, i, name, share) in sides {
        let value = percents.and_then(|whole| whole.get(i)).map_or_else(|| share.text().drawn.clone(), widget_core::format::percent_text);
        let label = format!("{name} {value}");
        let next = if summary.is_empty() { label } else { format!("{summary}  ·  {label}") };
        if !summary.is_empty() && cx.text.width(&next, &cx.ty(TypeRole::Label)) > width {
            break;
        }
        summary = next;
    }
    (!summary.is_empty()).then_some(summary)
}

pub(crate) fn whole_percents(parts: &[Part<'_>]) -> Option<Vec<u32>> {
    let fractions: Vec<f64> = parts.iter().map(|p| p.share.as_ref().filter(|s| s.prints_whole()).and_then(Share::fraction)).collect::<Option<_>>()?;
    widget_core::format::whole_percents(&fractions)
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

fn floored(fractions: &[Option<f64>], least: f64) -> Vec<Option<f64>> {
    let total: f64 = fractions.iter().flatten().sum();
    let mut lifted: Vec<bool> = fractions.iter().map(|f| f.is_some_and(|w| w > 0.0 && w < least)).collect();
    loop {
        let raised = lifted.iter().filter(|&&l| l).count() as f64 * least;
        let rest: f64 = fractions.iter().zip(&lifted).filter(|(_, l)| !**l).filter_map(|(f, _)| *f).sum();
        if !lifted.contains(&true) || raised >= total || rest <= 0.0 {
            return fractions.to_vec();
        }
        let scale = (total - raised) / rest;
        let mut more = false;
        for (f, l) in fractions.iter().zip(lifted.iter_mut()) {
            if !*l && f.is_some_and(|w| w > 0.0 && w * scale < least) {
                *l = true;
                more = true;
            }
        }
        if !more {
            return fractions.iter().zip(&lifted).map(|(f, l)| f.map(|w| if *l { least } else { w * scale })).collect();
        }
    }
}

fn spans(now: &[Piece], len_now: f64, next: Option<(&[Piece], f64)>, least: f64) -> (Vec<Span>, (f64, f64), bool) {
    let held = |pieces: &[Piece], len: f64| floored(&pieces.iter().map(|p| p.fraction).collect::<Vec<_>>(), if len > 0.0 { least / len } else { 0.0 });
    let now_w = held(now, len_now);
    let next_w = next.map(|(n, len)| held(n, len));
    let mut order: Vec<(Option<usize>, Option<usize>)> = now.iter().enumerate().map(|(k, p)| (Some(k), next.and_then(|(n, _)| n.iter().position(|q| q.key == p.key)))).collect();
    if let Some((n, _)) = next {
        order.extend(n.iter().enumerate().filter(|(_, q)| !now.iter().any(|p| p.key == q.key)).map(|(k, _)| (None, Some(k))));
    }
    let unread = now.iter().any(|p| p.fraction.is_none());
    let len_next = next.map_or(len_now, |(_, l)| l);
    let (mut at_now, mut at_next) = (0.0f64, 0.0f64);
    let mut out = Vec::with_capacity(order.len());
    for (a, b) in order {
        let w_now = a.and_then(|k| now_w[k]).unwrap_or(0.0);
        let known_now = a.is_none_or(|k| now[k].fraction.is_some());
        let w_next = match (next, b) {
            (None, _) => w_now,
            (Some(_), Some(k)) => next_w.as_ref().and_then(|n| n[k]).filter(|_| known_now).unwrap_or(w_now),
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

fn printed(f: &Facts<'_>, readout_shown: bool) -> Vec<String> {
    match &f.shape {
        Shape::Race { value, .. } => vec![match f.readout.printed().filter(|_| readout_shown) {
            Some(r) => r,
            None => value.text().drawn.clone(),
        }],
        Shape::Shares { whole, parts } => {
            if whole.text().look.is_missing() {
                return vec![whole.text().drawn.clone()];
            }
            if f.withheld.is_some() || f.unsplit.is_some() {
                return vec![whole.text().drawn.clone()];
            }
            parts
                .iter()
                .filter(|p| p.count.amount().is_some_and(|m| m > 0.0))
                .filter_map(|p| p.share.as_ref().map(|s| format!("{} {}", p.count.label, s.text().drawn)))
                .collect()
        }
        Shape::Sides { left, right, ratio } => {
            let mut sides = vec![format!("{} {}", left.label, left.text().drawn), format!("{} {}", right.label, right.text().drawn)];
            sides.extend(ratio.as_ref().map(|(r, decimals)| r.text(*decimals)).filter(|t| !t.is_empty()).map(|t| format!("{} {t}", crate::ratio::named(left.label, right.label))));
            sides
        }
        Shape::Split { ours, theirs, .. } => {
            let mut said: Vec<String> = ours.iter().map(|f| f.text().drawn.clone()).collect();
            if let Some((name, f)) = theirs {
                said.push(format!("{}: {}", name.map(|n| name_of(n).drawn).unwrap_or_default(), f.text().drawn));
            }
            said
        }
        Shape::Net { value, .. } => vec![value.text().drawn.clone()],
    }
}

pub(crate) fn printed_facts(f: &Facts<'_>, readout_shown: bool) -> widget_core::tooltip::Seen {
    use crate::facts::fact as of;
    let mut seen = widget_core::tooltip::Seen::new();
    match &f.shape {
        Shape::Race { value, .. } => match f.readout.printed().filter(|_| readout_shown) {
            Some(r) => seen.shows(of(crate::facts::READOUT), r),
            None => seen.shows(of(crate::facts::VALUE), value.text().drawn.clone()),
        },
        Shape::Shares { whole, parts } => {
            if whole.text().look.is_missing() || f.withheld.is_some() || f.unsplit.is_some() {
                seen.shows(of(crate::facts::WHOLE), whole.text().drawn.clone());
            } else {
                for p in parts.iter().filter(|p| p.count.amount().is_some_and(|m| m > 0.0)) {
                    if let Some(s) = &p.share {
                        seen.shows(of(crate::facts::SHARE).part(p.key.clone()), s.text().drawn.clone());
                    }
                }
            }
        }
        Shape::Sides { .. } | Shape::Split { .. } => {}
        Shape::Net { value, .. } => seen.shows(of(crate::facts::VALUE), value.text().drawn.clone()),
    }
    seen
}






pub(crate) const UNDRAWABLE: &str = "This row's figures are too large or too small to draw.";

fn rect_finite(r: &Rect) -> bool {
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite())
}

pub(crate) fn drawable(marks: &[Mark], labels: &[Rect], areas: &[(BarTarget, Rect)]) -> bool {
    let tween = |t: &Tween<Rect>| rect_finite(&t.from) && rect_finite(&t.to);
    let mark = |m: &Mark| match m {
        Mark::Bar { rect, .. } | Mark::Hatched { rect, .. } | Mark::Outline { rect, .. } => tween(rect),
        Mark::Tick { x, y0, y1, .. } => [x.from, x.to, *y0, *y1].iter().all(|v| v.is_finite()),
        Mark::Text { origin, .. } => [origin.from, origin.to].iter().all(|p| p.x.is_finite() && p.y.is_finite()),
        Mark::Focus { rect } | Mark::Art { rect, .. } | Mark::Rule { rect, .. } | Mark::From(Drill { from: rect, .. }) => rect_finite(rect),
        Mark::Shown { .. } | Mark::Own(_) | Mark::Leaving => true,
    };
    marks.iter().all(mark) && labels.iter().all(rect_finite) && areas.iter().all(|(_, r)| rect_finite(r))
}
