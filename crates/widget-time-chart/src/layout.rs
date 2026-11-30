use scene_marks::motion::Decimal;
use scene_marks::{Color, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::{ColourRole, TimeChartStyle, TypeRole};
use widget_core::ctx::Ctx;
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::series::{BLOCK_HOURS, History, MAX_SHIFT, Point as Reading, Summary};
use widget_core::model::{Paint, RowKey};
use widget_core::paint::{LegendEntry, legend_rows, tick_label};
use widget_core::{Art, AxisKey, Domain, Formatted, Look, Previous, TextValue, Value, capacity, format_value};

use crate::axis::{TimeTick, ValueAxis, time_ticks, value_axis};
use crate::family::TimeChart;
use crate::model::{Form, Interpolation, Role, Span, TimeChartModel, col};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChartTarget {
    Hour(i32),
    Legend(RowKey),
    Label(RowKey),
    Marker(RowKey),
    Gap(RowKey),
    LegendMore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zoom {
    Window(i32, i32),
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub x: f32,
    pub window: (i32, i32),
    pub moved: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartState {
    pub hover: Option<i32>,
    pub pointer_y: Option<f32>,
    pub pinned: Option<i32>,
    pub cursor: Option<i32>,
    pub line: Option<RowKey>,
    pub focus: Option<RowKey>,
    pub zoom: Option<Zoom>,
    pub drag: Option<Drag>,
    pub focused: bool,
    pub over: Option<ChartTarget>,
    pub legend_from: usize,
}

impl ChartState {
    pub fn shown_hour(&self) -> Option<i32> {
        self.pinned.or(self.hover).or(self.cursor)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spoken {
    pub name: String,
    pub printed: String,
    pub spoken: String,
    pub hour: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub from: Point,
    pub now: Point,
    pub next: Point,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinePlace {
    pub index: usize,
    pub key: RowKey,
    pub lineage: u64,
    pub colour: Color,
    pub width: f32,
    pub opacity: f32,
    pub area: bool,
    pub head: Option<Head>,
    pub last: Option<Reading>,
    pub spoken: Spoken,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndLabel {
    pub key: RowKey,
    pub colour: Color,
    pub art: Option<Art>,
    pub full_name: String,
    pub name: Option<ShapedText>,
    pub value: ShapedText,
    pub value_ink: Color,
    pub anchor: Tween<f32>,
    pub width: f32,
    pub partial: bool,
    pub name_room: f32,
    pub reading: Reading,
    pub who: Stamp,
    pub stamp: Stamp,
}

fn named(before: Option<&EndLabel>, name: &str, room: f32) -> Option<ShapedText> {
    before.filter(|e| e.full_name == name && e.name_room == room).and_then(|e| e.name.clone())
}

fn same_who(a: &EndLabel, b: &EndLabel) -> bool {
    a.key == b.key && a.colour == b.colour && a.art == b.art && a.name == b.name
}

fn same_value(a: &EndLabel, b: &EndLabel) -> bool {
    a.key == b.key && a.partial == b.partial && a.value == b.value && a.value_ink == b.value_ink && a.width == b.width && a.art.is_some() == b.art.is_some() && a.name.as_ref().map(|n| n.width) == b.name.as_ref().map(|n| n.width)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stamps {
    pub chunks: Vec<(u64, bool, Stamp)>,
    pub head: Stamp,
    pub ticks: Stamp,
    pub time: Stamp,
    pub tlabels: Stamp,
    pub markers: Stamp,
    pub legend: Stamp,
    pub hover: Stamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GapPlace {
    pub key: RowKey,
    pub x0: f32,
    pub x1: f32,
    pub reason: String,
    pub label: Option<ShapedText>,
    pub words: ShapedText,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarkerPlace {
    pub key: RowKey,
    pub hour: i32,
    pub at: f32,
    pub icon: Option<Art>,
    pub colour: Color,
    pub hit: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dot {
    pub key: RowKey,
    pub value: f32,
    pub colour: Color,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoverPlace {
    pub hour: i32,
    pub at: f32,
    pub px: f32,
    pub nearest: Option<RowKey>,
    pub dots: Vec<Dot>,
}

#[derive(Clone, Debug)]
pub struct ChartLayout {
    pub body: Rect,
    pub plot: Rect,
    pub small: bool,
    pub form: Form,
    pub origin: i32,
    pub hour: i32,
    pub covered: u64,
    pub window: (f32, f32),
    pub window_next: (f32, f32),
    pub shift: u32,
    pub chunk: u64,
    pub visible: (u64, u64),
    pub step: bool,
    pub px_per_hour: f32,
    pub grain: u64,
    pub x_origin: f32,
    pub domain: Domain,
    pub axis: ValueAxis,
    pub y_ticks: Vec<(Decimal, ShapedText)>,
    pub y_label_right: f32,
    pub time_ticks: Vec<(TimeTick, Option<ShapedText>)>,
    pub axis_band: Rect,
    pub legend: Option<(Rect, Vec<LegendEntry>, Vec<(ChartTarget, Rect)>)>,
    pub legend_next: usize,
    pub lines: Vec<LinePlace>,
    pub stack_key: u64,
    pub labels: Vec<EndLabel>,
    pub label_x: f32,
    pub label_lane: (f32, f32),
    pub gaps: Vec<GapPlace>,
    pub markers: Vec<MarkerPlace>,
    pub marker_lane: Rect,
    pub hover: Option<HoverPlace>,
    pub stamps: Stamps,
}

pub fn chunk_origin(l: &ChartLayout, chunk: u64) -> u64 {
    ((chunk * l.chunk) << l.shift) / l.grain * l.grain
}

pub fn axis_key() -> AxisKey {
    AxisKey(Key::of("time-chart-domain"))
}

impl ChartLayout {
    pub fn to_px(&self, at: f32) -> f32 {
        self.plot.x0 + (at - self.window.0) * self.px_per_hour
    }

    pub fn hour_at(&self, x: f32) -> i32 {
        let at = if self.px_per_hour > 0.0 { self.window.0 + (x - self.plot.x0) / self.px_per_hour } else { self.window.1 };
        let at = at.round().clamp(0.0, (self.covered.saturating_sub(1)) as f32);
        self.origin.saturating_add(at as i32)
    }

    pub fn y_px(&self, v: f32) -> f32 {
        let (lo, hi) = self.domain.shown_at_rest();
        if hi > lo { self.plot.y1 - (v - lo) / (hi - lo) * self.plot.height() } else { self.plot.y1 }
    }

    pub fn line(&self, key: &RowKey) -> Option<&LinePlace> {
        self.lines.iter().find(|l| &l.key == key)
    }
}

pub fn formatted(v: &Value, model: &TimeChartModel) -> Formatted {
    format_value(v, &model.spec().format, &FormatOptions::default()).unwrap_or_else(|_| {
        let text = v.measured().map_or_else(String::new, |f| f.to_string());
        Formatted { look: Look::Figure, drawn: text.clone(), exact: text.clone(), spoken: text, reason: None }
    })
}

pub fn name_of(t: Option<&TextValue>) -> Formatted {
    let fallback = TextValue::NotRecorded(widget_core::value::Reason::new(crate::model::NO_NAME).expect("fixed reason"));
    format_text(t.unwrap_or(&fallback), &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

fn window_of(model: &TimeChartModel, zoom: Option<Zoom>) -> (f32, f32) {
    let s = &model.series;
    let head = s.covered().saturating_sub(1) as f32;
    let off = |h: i32| (i64::from(h) - i64::from(s.origin())) as f32;
    let (a, z) = match (zoom, model.spec().span) {
        (Some(Zoom::Window(a, z)), _) => (off(a), off(z).min(head)),
        (Some(Zoom::Whole), _) | (None, Span::All) => (0.0, head),
        (None, Span::Trailing { hours }) => (head - hours as f32, head),
    };
    let a = a.min(z);
    (a, if z > a { z } else { a + 1.0 })
}

fn end_piece(h: &History, shift: u32, b: u64, head: f32, last: bool) -> Option<Piece> {
    let sum = h.bucket(shift, b);
    if sum.is_empty() {
        return None;
    }
    if shift == 0 || !uneven(&sum, false) {
        return Some(Piece { x: centre(b, shift, head), lo: b << shift, hi: (b + 1) << shift, sum });
    }
    let all = pieces_of(h, shift, b, head);
    if last { all.last().copied() } else { all.first().copied() }
}

fn edge(h: &History, shift: u32, b: u64, at: f32, head: f32, step: bool) -> Option<f32> {
    let a = end_piece(h, shift, b, head, true)?;
    let z = end_piece(h, shift, b + 1, head, false)?;
    let joined = a.sum.has_value() && !a.sum.breaks_after() && z.sum.has_value() && !z.sum.breaks_before();
    (joined && a.x < at && at <= z.x).then(|| if step { a.sum.last } else { a.sum.last + (z.sum.first - a.sum.last) * (at - a.x) / (z.x - a.x) })
}

fn data_extent(model: &TimeChartModel, window: (f32, f32), shift: u32) -> Option<(f64, f64)> {
    let s = &model.series;
    let head = s.covered().checked_sub(1)?;
    let headf = head as f32;
    let (w0, w1) = (window.0.max(0.0), window.1.min(headf).max(window.0.max(0.0)));
    let b0 = (w0.floor() as u64).min(head) >> shift;
    let b1 = (w1.floor() as u64).min(head) >> shift;
    let (lo, hi) = (b0 << shift, ((b1 + 1) << shift).min(s.covered()));
    let ranges: Vec<Summary> = s.lines().iter().map(|l| l.history.range(lo, hi, shift)).collect();
    let valued = || ranges.iter().filter(|r| r.has_value());
    match model.spec().form {
        Form::Lines => {
            let step = model.spec().interpolation == Interpolation::Step;
            let mut ext: Option<(f64, f64)> = None;
            let mut add = |a: f32, z: f32| {
                let (a, z) = (f64::from(a), f64::from(z));
                ext = Some(ext.map_or((a, z), |(x, y)| (x.min(a), y.max(z))));
            };
            for r in valued() {
                add(r.drawn_min(), r.drawn_max());
            }
            for line in s.lines() {
                let h = &line.history;
                if b0 > 0
                    && let Some(y) = edge(h, shift, b0 - 1, w0, headf, step)
                {
                    add(y, y);
                }
                if b1 < head >> shift
                    && let Some(y) = edge(h, shift, b1, w1, headf, step)
                {
                    add(y, y);
                }
            }
            ext
        }
        Form::Stacked => {
            let up: f64 = valued().map(|r| f64::from(r.drawn_max().max(0.0))).sum();
            let down: f64 = valued().map(|r| f64::from(r.drawn_min().min(0.0))).sum();
            valued().next().map(|_| (down, up))
        }
        Form::Share => valued().next().map(|_| (0.0, 1.0)),
    }
}

fn positive((lo, hi): (f32, f32)) -> (f32, f32) {
    (lo, if hi > lo { hi } else { lo.next_up() })
}

fn shift_for(hours_per_px: f32) -> u32 {
    let mut s = 0;
    while s < MAX_SHIFT && ((1u64 << s) as f32) < hours_per_px {
        s += 1;
    }
    s
}

pub fn centre(b: u64, shift: u32, head: f32) -> f32 {
    let lo = (b << shift) as f32;
    let span = ((1u64 << shift) - 1) as f32;
    (lo + f32::midpoint(span, 0.0)).min(head)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub x: f32,
    pub lo: u64,
    pub hi: u64,
    pub sum: Summary,
}

pub struct Raw<'a> {
    history: &'a History,
    lo: u64,
    hi: u64,
    hours: Option<Vec<Summary>>,
}

impl<'a> Raw<'a> {
    pub fn new(history: &'a History, lo: u64, hi: u64) -> Self {
        Raw { history, lo, hi, hours: None }
    }

    pub fn sum(&mut self, at: u64, n: u64) -> Summary {
        let (h, lo, hi) = (self.history, self.lo, self.hi);
        let hours = self.hours.get_or_insert_with(|| {
            let mut v = Vec::new();
            h.buckets(0, lo, usize::try_from(hi.saturating_sub(lo)).unwrap_or_default(), &mut v);
            v
        });
        let i = usize::try_from(at.saturating_sub(lo)).unwrap_or(usize::MAX).min(hours.len());
        let j = usize::try_from((at + n).saturating_sub(lo)).unwrap_or(usize::MAX).min(hours.len());
        hours[i..j].iter().fold(Summary::EMPTY, |acc, x| acc.then(*x))
    }
}

pub fn uneven(s: &Summary, share: bool) -> bool {
    if s.has_value() {
        !s.whole() || (s.is_exact() && s.is_partial()) || (share && s.drawn_min() < 0.0 && s.drawn_max() >= 0.0)
    } else {
        s.is_missing() && s.is_absent()
    }
}

pub fn split(raw: &mut Raw<'_>, shift: u32, b: u64, sum: Summary, head: f32, out: &mut Vec<Piece>) {
    if sum.is_empty() {
        return;
    }
    if shift == 0 || !uneven(&sum, false) {
        out.push(Piece { x: centre(b, shift, head), lo: b << shift, hi: (b + 1) << shift, sum });
        return;
    }
    let k = shift - 1;
    let n = 1u64 << k;
    let start = b << shift;
    let (l, r) = (raw.sum(start, n), raw.sum(start + n, n));
    split(raw, k, b << 1, l, head, out);
    split(raw, k, (b << 1) + 1, r, head, out);
}

pub fn pieces_of(h: &History, shift: u32, b: u64, head: f32) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut raw = Raw::new(h, b << shift, (b + 1) << shift);
    split(&mut raw, shift, b, h.bucket(shift, b), head, &mut out);
    out
}

fn line_look(model: &TimeChartModel, key: &RowKey, state: &ChartState, cx: &Ctx<'_>) -> (Color, f32, f32, bool) {
    let st = &cx.styles.time_chart;
    let spec = model.spec();
    let role = model.role(key);
    let colour = match role {
        Role::Tail => cx.ink(ColourRole::TextTertiary),
        _ => model.paint(key).resolve(cx.tokens),
    };
    let followed = spec.followed.as_ref() == Some(key) || state.focus.as_ref() == Some(key) || state.line.as_ref() == Some(key);
    let width = cx.stroke(if followed { st.focus_stroke } else { st.series_stroke });
    let mut opacity = if matches!(role, Role::Comparison | Role::Ceiling) { st.secondary_opacity } else { 1.0 };
    if state.focus.as_ref().is_some_and(|f| f != key) {
        opacity *= st.dim_opacity;
    }
    let area = spec.area && (spec.followed.is_none() || followed) || spec.followed.as_ref() == Some(key);
    (colour, width, opacity, area)
}

fn spoken(model: &TimeChartModel, key: &RowKey, name: Option<String>) -> Spoken {
    let name = name.unwrap_or_else(|| name_of(model.name(key)).spoken);
    let s = &model.series;
    match s.line(key).and_then(|l| l.history.last()) {
        Some(p) => {
            let f = formatted(&s.value(&p.reading), model);
            Spoken { name, printed: f.drawn, spoken: f.spoken, hour: Some(s.hour_of(u64::from(p.at))) }
        }
        None => Spoken { name, printed: String::new(), spoken: "No readings".into(), hour: None },
    }
}

fn glides(model: &TimeChartModel, next: &TimeChartModel, key: &RowKey) -> bool {
    let (Some(a), Some(b)) = (model.series.line(key), next.series.line(key)) else { return false };
    let (Some(at), Some(na)) = (model.series.covered().checked_sub(1), next.series.covered().checked_sub(1)) else { return false };
    let Some(here) = a.history.at(at) else { return false };
    let Some(v) = here.reading.drawn() else { return false };
    if na <= at || next.series.origin() != model.series.origin() {
        return false;
    }
    let span = b.history.range(at, na + 1, 0);
    let between = b.history.range(at + 1, na, 0);
    let partial = matches!(here.reading, widget_core::model::Reading::Value { bound: Some(_), .. });
    span.whole() && (na == at + 1 || (between.whole() && between.drawn_min() == v && between.drawn_max() == v && between.is_partial() == partial))
}

fn head_of(model: &TimeChartModel, next: Option<&TimeChartModel>, key: &RowKey, shift: u32) -> Option<Head> {
    let s = &model.series;
    let line = s.line(key)?;
    let at = s.covered().checked_sub(1)?;
    let p = line.history.at(at)?;
    let v = p.reading.drawn()?;
    let head = at as f32;
    let last = end_piece(&line.history, shift, at >> shift, head, true).filter(|p| p.sum.has_value());
    let from = last.map_or(Point::new(head, v), |p| Point::new(p.x, p.sum.last));
    let now = Point::new(head, v);
    let step = model.spec().interpolation == Interpolation::Step;
    let next = next
        .filter(|n| glides(model, n, key))
        .and_then(|n| {
            let nl = n.series.line(key)?;
            let na = n.series.covered().checked_sub(1)?;
            let np = nl.history.at(na)?;
            let ny = np.reading.drawn()?;
            let y = if step { v } else { ny };
            Some(Point::new((i64::from(n.series.hour_of(na)) - i64::from(s.origin())) as f32, y))
        })
        .unwrap_or(now);
    let partial = matches!(p.reading, widget_core::model::Reading::Value { bound: Some(_), .. });
    Some(Head { from, now, next, partial })
}

fn legend_hits(entries: &[LegendEntry], keys: &[ChartTarget], rect: Rect, note: Option<&str>, cx: &Ctx<'_>) -> Vec<(ChartTarget, Rect)> {
    let l = &cx.styles.legend;
    let rows = legend_rows(entries, rect.width(), note, cx);
    let row_h = if rows.is_empty() { rect.height() } else { rect.height() / rows.len() as f32 };
    let font = cx.ty(l.font);
    let mut out = Vec::new();
    for (r, range) in rows.iter().enumerate() {
        let top = rect.y0 + row_h * r as f32;
        let mut x = rect.x0;
        for i in range.clone() {
            let w = l.swatch + l.swatch_gap + cx.text.width(&entries[i].label, &font).min((rect.x1 - x - l.swatch - l.swatch_gap).max(0.0));
            out.push((keys[i].clone(), Rect::new(x, top, x + w, top + row_h)));
            x += w + l.entry_gap;
        }
    }
    out
}

fn bands_at(model: &TimeChartModel) -> Vec<Option<(f32, f32)>> {
    let s = &model.series;
    let none = vec![None; s.lines().len()];
    let Some(head) = s.covered().checked_sub(1) else { return none };
    let readings: Vec<Option<widget_core::model::Reading>> = s.lines().iter().map(|l| l.history.at(head).map(|p| p.reading)).collect();
    let unknown = readings.iter().flatten().any(|r| match r {
        widget_core::model::Reading::Value { bound, .. } => bound.is_some(),
        widget_core::model::Reading::Gap { kind, .. } => *kind != widget_core::model::series::GapKind::NotApplicable,
    });
    let values: Vec<Option<f64>> = readings.iter().map(|r| r.and_then(|r| r.drawn()).map(f64::from)).collect();
    let share = model.spec().form == Form::Share;
    if unknown || (share && values.iter().flatten().any(|v| *v < 0.0)) {
        return none;
    }
    let total: f64 = if share { values.iter().flatten().sum() } else { 1.0 };
    if share && total <= 0.0 {
        return none;
    }
    let (mut up, mut down) = (0.0f64, 0.0f64);
    values
        .iter()
        .map(|v| {
            let v = (*v)? / total;
            Some(if v >= 0.0 {
                up += v;
                ((up - v) as f32, up as f32)
            } else {
                down += v;
                (down as f32, (down - v) as f32)
            })
        })
        .collect()
}

pub fn layout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>) -> ChartLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, TimeChart>) -> ChartLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn stepped(before: &TimeChartModel, now: &TimeChartModel) -> (bool, bool) {
    let (a, b) = (&before.series, &now.series);
    let same_lines = a.origin() == b.origin() && a.lines().len() == b.lines().len() && b.reasons().starts_with(a.reasons());
    let extends = same_lines && a.lines().iter().zip(b.lines()).all(|(x, y)| x.key == y.key && x.lineage == y.lineage && y.history.extends(&x.history));
    let still = extends && a.covered() == b.covered() && a.lines().iter().zip(b.lines()).all(|(x, y)| x.history.count() == y.history.count());
    (extends, still)
}

struct Prior {
    layout: ChartLayout,
    extends: bool,
    still: bool,
    heads: bool,
}

#[expect(clippy::too_many_lines, reason = "the layout places every part of the chart from one set of measurements, in painter's order, and carries forward what the previous layout already made")]
fn layout_from(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, TimeChart>>) -> ChartLayout {
    let prior = previous.map(|p| {
        let (extends, still) = stepped(p.model, model);
        let next_same = match (p.next, next) {
            (None, None) => true,
            (Some(a), Some(b)) => stepped(a, b).1,
            _ => false,
        };
        Prior { extends: extends && p.model.spec == model.spec && p.model.looks == model.looks, still, heads: still && next_same, layout: p.layout }
    });
    let mut prior = prior;
    let st: &TimeChartStyle = &cx.styles.time_chart;
    let spec = model.spec();
    let s = &model.series;
    let small = body.width() <= st.small_width || body.height() <= st.small_height;
    let narrow = body.width() <= st.small_width;
    let keys: Vec<RowKey> = s.lines().iter().map(|l| l.key.clone()).collect();
    let head = s.covered().saturating_sub(1) as f32;

    let mut markers_all = model.marker_hours();
    markers_all.sort_by_key(|m| m.hour);
    let lane_h = if markers_all.is_empty() { 0.0 } else if small { st.marker_lane_small } else { st.marker_lane };
    let axis_top = body.y1 - st.x_axis_height;
    let bottom = axis_top - lane_h;

    let window = window_of(model, state.zoom);
    let window_next = next.map_or(window, |n| window_of(n, state.zoom));
    let mut spokens: Vec<Spoken> = s
        .lines()
        .iter()
        .enumerate()
        .map(|(index, l)| {
            let last = l.history.last();
            match prior.as_mut().filter(|p| p.extends).and_then(|p| p.layout.lines.get_mut(index)).filter(|b| b.key == l.key) {
                Some(b) if b.last == last => std::mem::take(&mut b.spoken),
                Some(b) => spoken(model, &l.key, Some(std::mem::take(&mut b.spoken.name))),
                None => spoken(model, &l.key, None),
            }
        })
        .collect();
    let mut labels: Vec<EndLabel> = Vec::new();
    let recency = st.end_label_recency_count as f32;
    let in_view = window.1 >= head;
    if spec.end_labels && in_view {
        let bands = bands_at(model);
        for (i, k) in keys.iter().enumerate() {
            if model.role(k) == Role::Tail {
                continue;
            }
            let Some(line) = s.line(k) else { continue };
            let Some(p) = line.history.last() else { continue };
            let Some(v) = p.reading.drawn() else { continue };
            if head - p.at as f32 > recency {
                continue;
            }
            let anchor_now = match spec.form {
                Form::Lines => v,
                Form::Stacked | Form::Share => {
                    let Some((a, z)) = bands[i] else { continue };
                    f32::midpoint(a, z)
                }
            };
            let gliding = spec.form == Form::Lines && spec.interpolation == Interpolation::Linear;
            let next_v = next.filter(|n| gliding && glides(model, n, k)).and_then(|n| n.series.line(k)?.history.last()?.reading.drawn()).unwrap_or(anchor_now);
            let before = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.labels.iter().find(|e| &e.key == k));
            let (value, value_ink) = match before.filter(|e| e.reading == p) {
                Some(e) => (e.value.clone(), e.value_ink),
                None => {
                    let negative = matches!(s.value(&p.reading).measured(), Some(f) if f.is_negative());
                    (cx.shape(&spokens[i].printed, TypeRole::Data, None), cx.ink(if negative { ColourRole::TextNegative } else { ColourRole::TextPrimary }))
                }
            };
            let art = model.art(k).cloned();
            let art_w = if art.is_some() { st.end_label_art } else { cx.styles.legend.swatch + cx.styles.legend.swatch_gap };
            let show_name = !small || art.is_none();
            let full_name = before.map_or_else(|| name_of(model.name(k)).drawn, |e| e.full_name.clone());
            let name = show_name.then(|| named(before, &full_name, st.end_label_width).unwrap_or_else(|| cx.shape(&full_name, TypeRole::Label, Some(st.end_label_width))));
            let name_w = name.as_ref().map_or(0.0, |n| n.width + st.end_label_inner_gap);
            let colour = line_look(model, k, state, cx).0;
            labels.push(EndLabel { key: k.clone(), colour, art, full_name, name, value, value_ink, anchor: Tween::new(anchor_now, next_v), width: art_w + name_w + 0.0, partial: matches!(p.reading, widget_core::model::Reading::Value { bound: Some(_), .. }), name_room: st.end_label_width, reading: p, who: Stamp::fresh(), stamp: Stamp::fresh() });
        }
        for l in &mut labels {
            l.width += l.value.width + if l.partial { cx.styles.bars.partial_tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
        }
    }
    let fit = |top: f32| capacity((top - f32::midpoint(st.end_label_height, 0.0), bottom.max(top + 1.0) + st.end_label_overhang), st.end_label_height, st.end_label_gap);
    let legend_for = |keys: &[RowKey]| -> (Vec<ChartTarget>, Vec<LegendEntry>, f32, usize) {
        let all: Vec<&RowKey> = keys.iter().filter(|k| model.role(k) != Role::Tail).collect();
        let n = all.len();
        if n == 0 {
            return (Vec::new(), Vec::new(), 0.0, 0);
        }
        let from = state.legend_from % n;
        let order: Vec<&RowKey> = all[from..].iter().chain(&all[..from]).copied().collect();
        let mut entries: Vec<LegendEntry> = order.iter().map(|k| LegendEntry { label: name_of(model.name(k)).drawn, colour: line_look(model, k, state, cx).0, hatched: false }).collect();
        let mut targets: Vec<ChartTarget> = order.iter().map(|k| ChartTarget::Legend((*k).clone())).collect();
        let rows = |e: &[LegendEntry]| legend_rows(e, body.width(), spec.unit.as_deref(), cx).len();
        let most = ((f32::midpoint(body.height(), 0.0) / st.legend_height).floor() as usize).max(1);
        let mut next = from;
        if rows(&entries) > most {
            let more = |hidden: usize| LegendEntry { label: format!("+{hidden} more"), colour: cx.ink(ColourRole::TextTertiary), hatched: true };
            let fits = |shown: usize| {
                let mut e = entries[..shown].to_vec();
                e.push(more(n - shown));
                rows(&e) <= most
            };
            let (mut lo, mut hi) = (1usize, n - 1);
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if fits(mid) { lo = mid } else { hi = mid - 1 }
            }
            entries.truncate(lo);
            entries.push(more(n - lo));
            targets.truncate(lo);
            targets.push(ChartTarget::LegendMore);
            next = (from + lo) % n;
        }
        let h = rows(&entries).min(most) as f32 * st.legend_height;
        (targets, entries, h, next)
    };
    let (mut legend_keys, mut entries, mut legend_h, mut legend_next) = if spec.legend { legend_for(&keys) } else { (Vec::new(), Vec::new(), 0.0, 0) };
    if labels.len() > fit(body.y0 + legend_h + st.plot_pad_top) && !spec.legend {
        (legend_keys, entries, legend_h, legend_next) = legend_for(&keys);
    }
    let top = body.y0 + legend_h + st.plot_pad_top;
    let room = fit(top);
    if labels.len() > room {
        let first = |e: &EndLabel| [spec.followed.as_ref(), state.focus.as_ref(), state.line.as_ref()].contains(&Some(&e.key));
        let mut order: Vec<usize> = (0..labels.len()).collect();
        order.sort_by_key(|&i| !first(&labels[i]));
        let mut keep = vec![false; labels.len()];
        for &i in order.iter().take(room) {
            keep[i] = true;
        }
        let mut k = keep.iter();
        labels.retain(|_| k.next().copied().unwrap_or(false));
    }
    let column = if labels.is_empty() {
        st.plot_right_pad
    } else {
        let widest = labels.iter().map(|l| l.width).fold(0.0f32, f32::max);
        let ratio = if narrow { st.end_label_narrow_ratio } else { st.end_label_column_ratio };
        let cap = st.end_label_max_column.max((body.width() * ratio).floor());
        cap.min(st.end_label_min_column.max((widest + st.end_label_pad).ceil()))
    };
    let span = window.1 - window.0;
    let shift_at = |left: f32| shift_for(span / ((body.x1 - column).max(left + 1.0) - left).max(f32::MIN_POSITIVE));
    let guess = shift_at(body.x0 + st.y_axis_min_width.ceil());
    let glide = (window.0.min(window_next.0), window.1.max(window_next.1));
    let measure = |shift: u32| {
        let both = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        };
        let all = both(data_extent(model, glide, shift), next.and_then(|n| data_extent(n, window_next, shift)));
        (all, all)
    };
    let (data, data_next) = measure(guess);
    let axis = value_axis(data, &spec.axis, &spec.format, small, st);
    let tick_format = if spec.form == Form::Share { widget_core::Format::Share } else { spec.format.clone() };
    let ticks_kept = prior.as_ref().is_some_and(|p| p.extends && p.layout.y_ticks.iter().map(|t| t.0).eq(axis.ticks.iter().copied()));
    let y_ticks: Vec<(Decimal, ShapedText)> = match prior.as_mut().filter(|_| ticks_kept) {
        Some(p) => std::mem::take(&mut p.layout.y_ticks),
        None => axis.ticks.iter().map(|d| (*d, cx.shape(&tick_label(*d, &tick_format), st.tick_font, None))).collect(),
    };
    let widest = y_ticks.iter().map(|(_, t)| t.width).fold(0.0f32, f32::max);
    let left = body.x0 + st.y_axis_min_width.max(widest + st.plot_gap + st.plot_gap).ceil();
    let right = (body.x1 - column).max(left + 1.0);
    let plot = Rect::new(left, top, right, bottom.max(top + 1.0));
    let px_per_hour = plot.width() / span;
    let shift = shift_for(1.0 / px_per_hour.max(f32::MIN_POSITIVE));
    let union = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    };
    let (data, data_next) = if shift == guess {
        (data, data_next)
    } else {
        let (d, n) = measure(shift);
        (union(data, d), union(data_next, n))
    };
    let target = positive((axis.lo as f32, axis.hi as f32));
    let as32 = |d: Option<(f64, f64)>| d.map_or(target, |(a, b)| positive((a as f32, b as f32)));
    let domain = Domain { key: axis_key(), target, data: Tween::new(as32(data), as32(data_next.or(data))) };
    let reach = span.max(window_next.1 - window_next.0).max(1.0) as u64;
    let grain = u64::from(BLOCK_HOURS).max(reach.next_power_of_two());
    let x_origin = ((window.0.max(0.0) as u64) / grain * grain) as f32;
    let label_x = plot.x1 + st.end_label_offset;
    let budget = (body.x1 - label_x).max(0.0);
    for l in &mut labels {
        if l.width > budget
            && let Some(n) = &l.name
        {
            let room = budget - (l.width - n.width);
            let before = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.labels.iter().find(|e| e.key == l.key));
            l.name = (room > 0.0).then(|| named(before, &l.full_name, room).unwrap_or_else(|| cx.shape(&l.full_name, TypeRole::Label, Some(room)))).filter(|n| !n.glyphs.is_empty());
            l.name_room = room;
        }
        l.width = l.width.min(budget);
        if let Some(e) = prior.as_ref().and_then(|p| p.layout.labels.iter().find(|e| e.key == l.key)) {
            if same_who(e, l) {
                l.who = e.who;
            }
            if same_value(e, l) {
                l.stamp = e.stamp;
            }
        }
    }
    let label_lane = (top - f32::midpoint(st.end_label_height, 0.0), plot.y1 + st.end_label_overhang);

    let lines: Vec<LinePlace> = s
        .lines()
        .iter()
        .enumerate()
        .map(|(index, l)| {
            let (colour, width, opacity, area) = line_look(model, &l.key, state, cx);
            let head = if spec.form == Form::Lines && in_view { head_of(model, next, &l.key, shift) } else { None };
            let last = l.history.last();
            let spoken = std::mem::take(&mut spokens[index]);
            LinePlace { index, key: l.key.clone(), lineage: l.lineage, colour, width, opacity, area, head, last, spoken }
        })
        .collect();
    let stack_key = Key::of((
        "stack",
        spec.form == Form::Share,
        lines.iter().map(|l| (l.lineage, l.colour.0, l.opacity.to_bits())).collect::<Vec<_>>(),
    ))
    .0;

    let off = |h: i32| (i64::from(h) - i64::from(s.origin())) as f32;
    let min_w = st.min_gap_width / px_per_hour.max(f32::MIN_POSITIVE);
    let gaps = model
        .gap_spans()
        .into_iter()
        .filter_map(|g| {
            let a = off(g.first).max(window.0);
            let z = g.last.map_or(head, |l| off(l).min(head)) + 1.0;
            let z = z.min(window.1.max(head) + 1.0);
            if z <= a {
                return None;
            }
            let z = z.max(a + min_w);
            let known = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.gaps.iter().find(|x| x.key == g.key && x.reason == g.reason)).map(|x| x.words.clone());
            let words = match known {
                Some(w) => w,
                None => {
                    let reason = widget_core::value::Reason::new(g.reason.clone()).ok()?;
                    cx.shape(&formatted(&Value::NotRecorded(reason), model).drawn, TypeRole::Micro, None)
                }
            };
            let label = ((z - a) * px_per_hour >= words.width + st.gap_label_gap).then(|| words.clone());
            Some(GapPlace { key: g.key, x0: a, x1: z, reason: g.reason, label, words })
        })
        .collect();

    let marker_lane = Rect::new(plot.x0, plot.y1, plot.x1, plot.y1 + lane_h);
    let mt = &model.markers;
    let (art_c, paint_c) = (mt.column(col::ART).unwrap_or_default(), mt.column(col::PAINT).unwrap_or_default());
    let mut last_icon = f32::NEG_INFINITY;
    let markers: Vec<MarkerPlace> = markers_all
        .into_iter()
        .filter_map(|m| {
            let at = off(m.hour);
            if at < window.0 || at > window.1.min(head) {
                return None;
            }
            let row = mt.row_at(m.row)?;
            let px = plot.x0 + (at - window.0) * px_per_hour;
            let art = row.cells[art_c].art().cloned();
            let icon = art.filter(|_| lane_h >= st.marker_lane && px - last_icon >= st.marker_icon_gap);
            if icon.is_some() {
                last_icon = px;
            }
            let size = if icon.is_some() { st.marker_icon } else if lane_h >= st.marker_lane { st.marker_tick } else { st.marker_tick_small };
            let colour = row.cells[paint_c].paint().map_or_else(|| cx.ink(ColourRole::TextSecondary), |p: Paint| p.resolve(cx.tokens));
            let half = f32::midpoint(size.max(st.marker_icon), 0.0);
            let hit = Rect::new(px - half, marker_lane.y0, px + half, marker_lane.y1);
            Some(MarkerPlace { key: row.key.clone(), hour: m.hour, at, icon, colour, hit })
        })
        .collect();

    let axis_band = Rect::new(plot.x0, axis_top, plot.x1, body.y1);
    let tick_font = cx.ty(st.tick_font);
    let fresh_ticks = time_ticks(s.origin().saturating_add(window.0.floor() as i32), s.origin().saturating_add(window.1.ceil() as i32), plot.width(), st);
    let years = |t: &mut dyn Iterator<Item = &TimeTick>| t.filter(|t| t.major && t.label.is_some()).map(|t| t.hour).collect::<Vec<_>>();
    let same_years = prior.as_ref().is_some_and(|p| years(&mut p.layout.time_ticks.iter().map(|x| &x.0)) == years(&mut fresh_ticks.iter()));
    let same_ticks = prior.as_ref().is_some_and(|p| p.layout.time_ticks.iter().map(|x| &x.0).eq(fresh_ticks.iter()));
    let time_ticks: Vec<(TimeTick, Option<ShapedText>)> = match prior.as_mut().filter(|_| same_ticks) {
        Some(p) => std::mem::take(&mut p.layout.time_ticks),
        None => {
            let mut before: Vec<(TimeTick, Option<ShapedText>)> = prior.as_mut().map(|p| std::mem::take(&mut p.layout.time_ticks)).unwrap_or_default();
            fresh_ticks
                .into_iter()
                .map(|t| {
                    let kept = before.iter_mut().find(|(b, _)| b.label == t.label && b.label.is_some()).and_then(|(_, sh)| sh.take());
                    let shaped = kept.or_else(|| t.label.as_ref().map(|l| cx.text.shape(l, &tick_font, None)));
                    (t, shaped)
                })
                .collect()
        }
    };

    let mut legend_kept = false;
    let legend = (!entries.is_empty()).then(|| {
        let rect = Rect::new(body.x0, body.y0, body.x1, body.y0 + legend_h);
        match prior.as_mut().filter(|p| p.extends).and_then(|p| p.layout.legend.take()).filter(|(r, e, h)| *r == rect && *e == entries && h.iter().map(|x| &x.0).eq(legend_keys.iter())) {
            Some(kept) => {
                legend_kept = true;
                kept
            }
            None => {
                let hits = legend_hits(&entries, &legend_keys, rect, spec.unit.as_deref(), cx);
                (rect, entries, hits)
            }
        }
    });

    let chunk = u64::from(st.history_chunk_count.max(1));
    let last_hour = s.covered().saturating_sub(1);
    let first_bucket = (window.0.min(window_next.0).max(0.0) as u64).min(last_hour) >> shift;
    let last_bucket = ((window.1.max(window_next.1).max(0.0).ceil() as u64).min(last_hour) >> shift).saturating_add(1).min(last_hour >> shift);
    let visible = (first_bucket / chunk, last_bucket / chunk);
    let step = spec.interpolation == Interpolation::Step;
    let fresh = Stamp::fresh;
    let mut stamps = Stamps { chunks: Vec::new(), head: fresh(), ticks: fresh(), time: fresh(), tlabels: fresh(), markers: fresh(), legend: fresh(), hover: fresh() };
    if let Some(p) = &prior {
        let b = &p.layout;
        let styled = |x: &LinePlace, y: &LinePlace| x.key == y.key && x.lineage == y.lineage && x.colour == y.colour && x.width == y.width && x.opacity == y.opacity && x.area == y.area;
        let styles = b.lines.len() == lines.len() && b.lines.iter().zip(&lines).all(|(x, y)| styled(x, y));
        let history = p.extends && b.plot == plot && b.shift == shift && b.chunk == chunk && b.grain == grain && b.form == spec.form && b.step == step && b.stack_key == stack_key && styles;
        for c in visible.0..=visible.1 {
            let sealed = ((c + 1) * chunk) << shift < s.covered();
            let kept = b.stamps.chunks.iter().find(|x| x.0 == c).filter(|x| history && (x.1 || p.still)).map(|x| x.2);
            stamps.chunks.push((c, sealed, kept.unwrap_or_else(fresh)));
        }
        if history && p.heads && b.visible.1 == visible.1 && b.lines.iter().zip(&lines).all(|(x, y)| x.head == y.head) {
            stamps.head = b.stamps.head;
        }
        if ticks_kept && b.plot == plot {
            stamps.ticks = b.stamps.ticks;
        }
        if same_years && b.gaps == gaps && b.x_origin == x_origin && b.plot == plot && b.origin == s.origin() {
            stamps.time = b.stamps.time;
        }
        if same_ticks && b.axis_band == axis_band && b.origin == s.origin() && b.x_origin == x_origin && b.plot == plot {
            stamps.tlabels = b.stamps.tlabels;
        }
        let drawn = |m: &MarkerPlace| (m.key.clone(), m.at, m.icon.clone(), m.colour, m.hit.width(), m.hit.y0, m.hit.y1);
        if b.markers.len() == markers.len() && b.markers.iter().map(drawn).eq(markers.iter().map(drawn)) && b.x_origin == x_origin && b.px_per_hour == px_per_hour {
            stamps.markers = b.stamps.markers;
        }
        if legend_kept {
            stamps.legend = b.stamps.legend;
        }
    } else {
        for c in visible.0..=visible.1 {
            stamps.chunks.push((c, ((c + 1) * chunk) << shift < s.covered(), fresh()));
        }
    }
    let mut layout = ChartLayout {
        body,
        plot,
        small,
        form: spec.form,
        origin: s.origin(),
        hour: s.hour(),
        covered: s.covered(),
        window,
        window_next,
        shift,
        chunk,
        visible,
        step,
        px_per_hour,
        grain,
        x_origin,
        domain,
        axis,
        y_ticks,
        y_label_right: plot.x0 - st.plot_gap,
        time_ticks,
        axis_band,
        legend,
        legend_next,
        lines,
        stack_key,
        labels,
        label_x,
        label_lane,
        gaps,
        markers,
        marker_lane,
        hover: None,
        stamps,
    };
    layout.hover = hover(model, &layout, state);
    if let Some(p) = &prior
        && p.layout.hover == layout.hover
        && p.layout.plot == layout.plot
    {
        layout.stamps.hover = p.layout.stamps.hover;
    }
    layout
}

fn hover(model: &TimeChartModel, l: &ChartLayout, state: &ChartState) -> Option<HoverPlace> {
    let hour = state.shown_hour()?;
    let s = &model.series;
    let at = s.offset(hour)? as f32;
    if at < l.window.0 || at > l.window.1 || hour > s.hour() {
        return None;
    }
    let mut dots = Vec::new();
    for line in &l.lines {
        if l.form != Form::Lines {
            break;
        }
        let Some((_, v)) = s.value_at(&line.key, hour) else { continue };
        let Some(m) = v.measured() else { continue };
        dots.push(Dot { key: line.key.clone(), value: m.plotted(), colour: line.colour, partial: matches!(v, Value::Partial { .. }) });
    }
    let nearest = state.line.clone().or_else(|| {
        let y = state.pointer_y?;
        dots.iter().min_by(|a, b| (l.y_px(a.value) - y).abs().total_cmp(&(l.y_px(b.value) - y).abs())).map(|d| d.key.clone())
    });
    Some(HoverPlace { hour, at, px: l.to_px(at), nearest, dots })
}
