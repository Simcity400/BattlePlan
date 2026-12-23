use widget_core::Resolve;
use std::sync::Arc;

use scene_marks::motion::Decimal;
use scene_marks::{Color, Key, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::{TimeChartStyle, TypeRole};
use widget_core::ctx::Ctx;
use widget_core::date_chip::DateChip;
use widget_core::model::series::{BLOCK_HOURS, MAX_SHIFT};
use widget_core::model::{Paint, RowKey};
use widget_core::legend_at::LegendAt;
use widget_core::paint::{LegendEntry, legend_places, legend_rows_at, tick_labels};
use widget_core::{Art, AxisKey, Domain, Previous, Shown, capacity, stamp};

use crate::axis::{Measured, TimeTick, ValueAxis, log_axis, time_ticks, value_axis};
use crate::facts::{bands_at, data_extent, end_piece, glides, hold_hours, lit_gaps, positive_extent, runs_hold_alike};
use crate::family::TimeChart;
pub use crate::facts::{Piece, Raw, name_of, split, uneven};
use crate::facts::{said_hovered, said_last};
use crate::model::{Answer, Form, Interpolation, Role, Scale, Span, TimeChartModel, col};
use crate::months::{self, MonthsPlace};
use crate::paints::Paints;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ChartTarget {
    Plot,
    Hour(i32),
    Legend(RowKey),
    Label(RowKey),
    Marker(RowKey),
    MarkerGap(RowKey),
    Gap(RowKey),
    LegendMore,
    LabelMore,
    Unread,
    Readout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zoom {
    Window(i32, i32),
    Whole,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub x: f32,
    pub window: (i32, i32),
    pub moved: bool,
    pub pressed: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartState {
    pub expanded: bool,
    pub hover: Option<i32>,
    pub pointer_y: Option<f32>,
    pub pointer_x: Option<f32>,
    pub cursor: Option<i32>,
    pub line: Option<RowKey>,
    pub zoom: Option<Zoom>,
    pub drag: Option<Drag>,
    pub focused: bool,
    pub over: Option<ChartTarget>,
    pub legend_open: bool,
    pub playback: Option<i32>,
    pub exact: Option<Exactly>,
    pub drill: Option<i32>,
    pub root: Option<i32>,
    pub labels: Vec<RowKey>,
}

#[derive(Clone, Debug)]
pub struct Exactly {
    pub hour: i32,
    pub read: Result<Arc<TimeChartModel>, widget_core::value::Reason>,
}

impl PartialEq for Exactly {
    fn eq(&self, other: &Self) -> bool {
        self.hour == other.hour
            && match (&self.read, &other.read) {
                (Ok(a), Ok(b)) => Arc::ptr_eq(a, b),
                (Err(a), Err(b)) => a == b,
                _ => false,
            }
    }
}

impl Exactly {
    pub fn at(exact: Option<&Exactly>, hour: i32) -> Option<&Exactly> {
        exact.filter(|e| e.hour == hour)
    }
}

impl ChartState {
    pub fn wanted(&self, model: &TimeChartModel) -> Option<i32> {
        let hour = self.shown_hour()?;
        (model.summarised(hour) && Exactly::at(self.exact.as_ref(), hour).is_none()).then_some(hour)
    }

    pub fn read(&self, hour: i32, read: Result<TimeChartModel, widget_core::value::Reason>) -> ChartState {
        ChartState { exact: Some(Exactly { hour, read: read.map(Arc::new) }), ..self.clone() }
    }

    pub fn pointed(&self) -> Option<ChartTarget> {
        match &self.over {
            Some(t) if !matches!(t, ChartTarget::Plot | ChartTarget::Hour(_)) => Some(t.clone()),
            _ => self.hover.or(self.cursor).map(ChartTarget::Hour),
        }
    }

    pub fn shown_hour(&self) -> Option<i32> {
        match &self.over {
            None | Some(ChartTarget::Plot | ChartTarget::Hour(_) | ChartTarget::Gap(_)) => self.hover.or(self.cursor),
            Some(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Spoken {
    pub name: String,
    pub printed: String,
    pub spoken: String,
    pub hour: Option<i32>,
    pub shown: Option<Shown>,
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tail {
    pub anchor: f32,
    pub bucket: u64,
    pub y: f32,
    pub shown: Shown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub from: Point,
    pub now: Point,
    pub next: Point,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinePlace {
    pub index: usize,
    pub key: RowKey,
    pub role: Role,
    pub lineage: u64,
    pub colour: Color,
    pub width: f32,
    pub dash: Option<(f32, f32)>,
    pub opacity: f32,
    pub area: bool,
    pub sparse: bool,
    pub points: u64,
    pub tail: Option<Tail>,
    pub stamp: Stamp,
    pub head: Option<Head>,
    pub now: Option<Answer>,
    pub spoken: Spoken,
    pub top: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BandPlace {
    pub min: f32,
    pub max: f32,
    pub fill: Color,
    pub label: Option<ShapedText>,
    pub label_text: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThresholdPlace {
    pub value: f32,
    pub colour: Color,
    pub label: Option<ShapedText>,
    pub label_text: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    Solid,
    Dashed((f32, f32)),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LabelMore {
    pub keys: Vec<RowKey>,
    pub text: ShapedText,
    pub rect: Rect,
    pub stamp: Stamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndLabel {
    pub key: RowKey,
    pub colour: Color,
    pub also: Vec<Color>,
    pub with: Vec<RowKey>,
    pub flags: Vec<Art>,
    pub strong: bool,
    pub value_only: bool,
    pub sample: Option<Sample>,
    pub art: Option<Art>,
    pub unshown: Option<Arc<str>>,
    pub full_name: String,
    pub name: Option<ShapedText>,
    pub value: ShapedText,
    pub value_ink: Color,
    pub opacity: f32,
    pub anchor: Tween<f32>,
    pub width: f32,
    pub shown: Shown,
    pub name_room: f32,
    pub reading: Option<Answer>,
    pub printed: String,
    pub drawn: String,
    pub who: Stamp,
    pub stamp: Stamp,
}

impl EndLabel {
    pub(crate) fn colour_leader(&self) -> bool {
        self.value_only || self.art.as_ref().is_some_and(|art| !art.is_flag())
    }

    pub(crate) fn swatches(&self) -> usize {
        if self.sample.is_some() && self.also.is_empty() { 0 } else { 1 + self.also.len() }
    }
}

fn named(before: Option<&EndLabel>, name: &str, room: f32, strong: bool) -> Option<ShapedText> {
    before.filter(|e| e.full_name == name && e.name_room == room && e.strong == strong).and_then(|e| e.name.clone())
}

fn same_room(a: &EndLabel, b: &EndLabel) -> bool {
    a.value_only == b.value_only && a.with == b.with && a.colour == b.colour && a.also == b.also && a.flags == b.flags && a.strong == b.strong && a.sample == b.sample && a.name_room == b.name_room && a.opacity == b.opacity && a.name.as_ref().map(|n| n.width) == b.name.as_ref().map(|n| n.width)
}

fn same_reading(a: &EndLabel, b: &EndLabel) -> bool {
    a.reading == b.reading && a.printed == b.printed && a.drawn == b.drawn && a.shown == b.shown && a.width == b.width
}

fn label_stamps(model: &TimeChartModel, before: &TimeChartModel, now: &mut EndLabel, was: &EndLabel) {
    let (Some(i), Some(j)) = (model.looks.position(&now.key), before.looks.position(&was.key)) else { return };
    let (row, prev) = ((&model.looks, i), (&before.looks, j));
    let room = same_room(was, now);
    now.who = stamp::row_stamp(row, Some((prev, was.who)), None, room);
    let format = model.spec().format == before.spec().format;
    now.stamp = stamp::row_stamp(row, Some((prev, was.stamp)), None, room && format && same_reading(was, now));
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stamps {
    pub chunks: Vec<(u64, bool, Stamp, u64)>,
    pub overlays: Stamp,
    pub head: Stamp,
    pub dots: Stamp,
    pub ticks: Stamp,
    pub time: Stamp,
    pub tlabels: Stamp,
    pub markers: Stamp,
    pub legend: Stamp,
    pub hover: Stamp,
    pub unread: Stamp,
    pub playhead: Stamp,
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
    pub unshown: Option<Arc<str>>,
    pub colour: Color,
    pub shown: Shown,
    pub hit: Rect,
    pub ruled: bool,
    pub label: Option<ShapedText>,
    pub ink: Color,
    pub rule: Vec<(f32, f32, Color)>,
    pub folded: Vec<RowKey>,
    pub count: Option<ShapedText>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dot {
    pub key: RowKey,
    pub value: f32,
    pub colour: Color,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoverPlace {
    pub hour: i32,
    pub at: f32,
    pub px: f32,
    pub nearest: Option<RowKey>,
    pub on: Option<RowKey>,
    pub dots: Vec<Dot>,
    pub chip: Option<DateChip>,
    pub exact: Option<Exactly>,
    pub held: Option<Exactly>,
}

impl HoverPlace {
    pub(crate) fn held(model: &TimeChartModel, state: &ChartState, hour: i32) -> Option<Exactly> {
        let held = state.exact.as_ref().filter(|e| e.hour != hour && e.read.is_ok())?;
        model.summarised(hour).then(|| held.clone())
    }
}

#[derive(Clone, Debug)]
pub struct ChartLayout {
    pub body: Rect,
    pub headline: Option<ShapedText>,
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
    pub hold: (u64, u64),
    pub scale: Scale,
    pub axis: ValueAxis,
    pub y_ticks: Vec<(Decimal, ShapedText)>,
    pub y_label_right: f32,
    pub time_ticks: Vec<(TimeTick, Option<ShapedText>)>,
    pub tick_widths: Measured,
    pub axis_band: Rect,
    pub playhead: Option<DateChip>,
    pub hidden_ticks: Vec<i32>,
    pub legend: Option<(Rect, Vec<LegendEntry>, Vec<(ChartTarget, Rect)>)>,
    pub readings: Vec<LegendReading>,
    pub placed: LegendAt,
    pub legend_hidden: Option<Shown>,
    pub lines: Vec<LinePlace>,
    pub stack_key: u64,
    pub mark_ring: Color,
    pub last_gap_end: u64,
    pub labels: Vec<EndLabel>,
    pub label_order: Vec<RowKey>,
    pub label_more: Option<LabelMore>,
    pub label_x: f32,
    pub label_lane: (f32, f32),
    pub gaps: Vec<GapPlace>,
    pub unread: Option<ShapedText>,
    pub markers: Vec<MarkerPlace>,
    pub marker_gaps: Vec<GapPlace>,
    pub marker_lane: Rect,
    pub bands: Vec<BandPlace>,
    pub thresholds: Vec<ThresholdPlace>,
    pub hover: Option<HoverPlace>,
    pub pointer: Option<f32>,
    pub months: Option<MonthsPlace>,
    pub playback: Option<(i32, f32)>,
    pub tip_rows: usize,
    pub tip_list: usize,
    pub paints: Paints,
    pub panels: Option<crate::panels::PanelsPlace>,
    pub value_slot: (Vec<String>, f32),
    pub figure_widths: Vec<(String, f32)>,
    pub stacked: Plot,
    pub under: Option<Box<ChartLayout>>,
    pub readout: Option<Readout>,
    pub stamps: Stamps,
    pub max_aspect: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegendReading {
    pub name: ShapedText,
    pub value: ShapedText,
    pub width: f32,
}

fn legend_readings(model: &TimeChartModel, entries: &[LegendEntry], room: f32, cx: &Ctx<'_>) -> Vec<LegendReading> {
    let st = &cx.styles.legend;
    let mut left = room;
    let mut readings = Vec::new();
    for entry in entries {
        let Some(id) = &entry.id else { return Vec::new() };
        if entry.art.as_ref().is_none_or(Art::is_flag) || entry.dash.is_some() || entry.clipped {
            return Vec::new();
        }
        let name = cx.shape(&entry.label, TypeRole::BodyStrong, None);
        let Some(said) = said_last(model, &RowKey(id.clone())).filter(|said| !said.text.drawn.is_empty()) else { return Vec::new() };
        let value = cx.shape(&said.text.drawn, TypeRole::FigureTotal, None);
        let width = cx.styles.table.media_art_w + st.swatch_gap + name.width.max(value.width).ceil();
        if width > left {
            return Vec::new();
        }
        left -= width + st.entry_gap + st.entry_gap;
        readings.push(LegendReading { name, value, width });
    }
    readings
}

#[derive(Clone, Debug)]
pub struct Readout {
    pub rect: Rect,
    pub figure: ShapedText,
    pub said: ShapedText,
    pub spoken: String,
    pub stamp: Stamp,
}

impl PartialEq for Readout {
    fn eq(&self, o: &Self) -> bool {
        (self.rect, &self.figure, &self.said, &self.spoken) == (o.rect, &o.figure, &o.said, &o.spoken)
    }
}

pub(crate) fn chunk_origin(l: &ChartLayout, chunk: u64) -> u64 {
    ((chunk * l.chunk) << l.shift) / l.grain * l.grain
}

pub(crate) fn merge_tolerance(domain: &Domain, plot: Rect, width: f32) -> f32 {
    let (lo, hi) = domain.shown_at_rest();
    let exact = if hi > lo && plot.height() > 0.0 { f32::midpoint(width, 0.0) * (hi - lo) / plot.height() } else { 0.0 };
    if exact.is_finite() && exact > 0.0 { exact.log2().floor().exp2() } else { 0.0 }
}

fn value_texts(form: Form, format: &widget_core::Format, (lo, hi): (f64, f64)) -> Vec<String> {
    let mut texts = vec![widget_core::missing::BLANK_VALUE.to_owned()];
    if form == Form::Share {
        texts.extend(widget_core::format::share_samples());
    } else {
        let compact = widget_core::format::FormatOptions { compact: true, ..widget_core::format::FormatOptions::default() };
        for bound in [lo, hi].into_iter().filter(|b| b.is_finite() && *b != 0.0) {
            for figure in widget_core::format::compact_samples(bound) {
                let Ok(fixed) = widget_core::Fixed::from_f64(figure) else { continue };
                if let Ok(f) = widget_core::format::format_value(&widget_core::Value::known(fixed), format, &compact) {
                    texts.push(f.drawn);
                }
            }
        }
    }
    let mut texts: Vec<String> = texts.into_iter().map(|t| t.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect()).collect();
    texts.sort();
    texts.dedup();
    texts
}

fn widest_value(texts: &[String], cx: &Ctx<'_>) -> f32 {
    widest_value_from(texts, cx, &[]).0
}

fn widest_value_from(texts: &[String], cx: &Ctx<'_>, carried: &[(String, f32)]) -> (f32, Vec<(String, f32)>) {
    let mut used: Vec<(String, f32)> = Vec::new();
    let mut width = |text: &str| {
        if let Some(&(_, w)) = used.iter().find(|(t, _)| t == text) {
            return w;
        }
        let w = carried.iter().find(|(t, _)| t == text).map_or_else(|| cx.shape(text, TypeRole::Data, None).width, |&(_, w)| w);
        used.push((text.to_owned(), w));
        w
    };
    let digit = ('0'..='9').map(|d| width(&d.to_string())).fold(0.0f32, f32::max);
    let widest = texts.iter().map(|t| t.chars().map(|c| if c.is_ascii_digit() { digit } else { width(c.encode_utf8(&mut [0; 4])) }).sum::<f32>()).fold(0.0f32, f32::max);
    (widest, used)
}

pub fn axis_key() -> AxisKey {
    AxisKey(Key::of("time-chart-domain"))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plot {
    pub ns: &'static str,
    lower_plot_bottom: Option<f32>,
    pub shared_legend: bool,
    pub form: Option<Form>,
    pub margins: (f32, f32),
}

impl Plot {
    pub(crate) const ONLY: Plot = Plot { ns: "tc", lower_plot_bottom: None, shared_legend: false, form: None, margins: (0.0, 0.0) };
    pub(crate) const UNDER: Plot = Plot { ns: "tc-under", form: Some(Form::Stacked), ..Self::ONLY };

    pub fn dates(self) -> bool {
        self.lower_plot_bottom.is_none()
    }

    fn aligned(self, l: &ChartLayout, body: Rect) -> Self {
        Plot { margins: (l.plot.x0 - body.x0, body.x1 - l.plot.x1), ..self }
    }

    pub fn interactive(self) -> bool {
        self.ns == Self::ONLY.ns
    }

    pub fn domain(self) -> AxisKey {
        if self.interactive() { axis_key() } else { AxisKey(Key::of(("time-chart-domain", self.ns))) }
    }
}

fn fills_at(model: &TimeChartModel, share: bool, lines: &[LinePlace], hour: i32, y_px: impl Fn(f32) -> f32, cx: &Ctx<'_>) -> Vec<(f32, f32, Color)> {
    let panel = cx.ink(scene_style::ColourRole::GlassPanelFlat);
    let opacity = cx.styles.time_chart.stack_fill_opacity;
    bands_at(model, share, hour, true)
        .into_iter()
        .zip(lines)
        .filter_map(|(band, line)| {
            let (a, z) = band.filter(|(a, z)| z > a)?;
            let c = line.colour;
            let fill = widget_core::ctx::mix(panel, Color::rgba(c.r(), c.g(), c.b(), u8::MAX), opacity * line.opacity);
            Some((y_px(z), y_px(a), fill))
        })
        .collect()
}

fn fill_at(fills: &[(f32, f32, Color)], y: f32) -> Option<Color> {
    fills.iter().find(|&&(top, bottom, _)| top <= y && y <= bottom).map(|&(.., fill)| fill)
}

fn rule_inks(fills: &[(f32, f32, Color)], (top, bottom): (f32, f32), bare: Color, on_fill: impl Fn(Color) -> Color) -> Vec<(f32, f32, Color)> {
    let mut cuts: Vec<f32> = fills.iter().flat_map(|&(a, z, _)| [a, z]).map(|y| y.clamp(top, bottom)).chain([top, bottom]).collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    let mut out: Vec<(f32, f32, Color)> = Vec::with_capacity(cuts.len());
    for (&a, &z) in cuts.iter().zip(cuts.iter().skip(1)) {
        let ink = fill_at(fills, f32::midpoint(a, z)).map_or(bare, &on_fill);
        match out.last_mut() {
            Some(last) if last.2 == ink => last.1 = z,
            _ => out.push((a, z, ink)),
        }
    }
    out
}

pub fn softened(paint: Paint, soft: bool, cx: &Ctx<'_>) -> Color {
    widget_core::paint::softened(paint, soft, cx)
}

pub fn jumped(before: &TimeChartModel, now: &TimeChartModel, hours: u32) -> bool {
    let (a, b) = (before.spec(), now.spec());
    let asked = a.measure != b.measure || a.format != b.format || a.unit != b.unit || a.span != b.span || a.axis != b.axis || a.log != b.log || a.split != b.split || a.end_labels != b.end_labels || a.form != b.form;
    before.hour().abs_diff(now.hour()) > hours || before.origin() != now.origin() || asked
}

impl ChartLayout {
    pub(crate) fn to_px(&self, at: f32) -> f32 {
        self.plot.x0 + (at - self.window.0) * self.px_per_hour
    }

    pub fn hour_at(&self, x: f32) -> i32 {
        if let Some(m) = &self.months
            && let Some(s) = m.slot_at(x)
        {
            return m.hour_of(s);
        }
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

    pub(crate) fn tick_shown(&self, hour: i32) -> bool {
        !self.hidden_ticks.contains(&hour)
    }

    pub(crate) fn playhead_chip(&self, cx: &Ctx<'_>) -> Option<&DateChip> {
        let hover = self.hover.as_ref().and_then(|h| h.chip.as_ref());
        self.playhead.as_ref().filter(|chip| chip.clear_of(hover, cx))
    }
}

pub(crate) fn date_chip(hour: i32, x: f32, l: &ChartLayout, prior: Option<&DateChip>, cx: &Ctx<'_>) -> DateChip {
    widget_core::date_chip::place(hour, true, x, Rect::new(l.plot.x0, l.axis_band.y0, l.body.x1, l.axis_band.y1), prior, cx)
}

fn hidden_ticks(l: &ChartLayout, cx: &Ctx<'_>) -> Vec<i32> {
    let chips: Vec<(f32, f32)> = l.playhead_chip(cx).into_iter().chain(l.hover.iter().filter_map(|h| h.chip.as_ref())).map(|c| c.clearance(cx)).collect();
    l.time_ticks
        .iter()
        .filter_map(|(t, text)| {
            let text = text.as_ref()?;
            let x = l.to_px((i64::from(t.hour) - i64::from(l.origin)) as f32);
            chips.iter().any(|&(a, b)| x < b && x + text.width > a).then_some(t.hour)
        })
        .collect()
}


pub(crate) fn window_of(model: &TimeChartModel, zoom: Option<Zoom>) -> (f32, f32) {
    let head = model.covered().saturating_sub(1) as f32;
    let off = |h: i32| (i64::from(h) - i64::from(model.origin())) as f32;
    let day = if model.spec().months.is_some() { 1.0 } else { widget_core::date::HOURS_PER_DAY as f32 };
    let (a, z, least) = match (zoom, model.spec().span) {
        (Some(Zoom::Window(a, z)), _) => (off(a), off(z).min(head), 1.0),
        (Some(Zoom::Whole), _) | (None, Span::All) => (off(model.first()), head, day),
        (None, Span::Trailing { hours }) => ((head - hours as f32).max(off(model.first())), head, day.min(hours as f32)),
    };
    let a = a.min(z);
    (a, z.max(a + least))
}

pub(crate) fn playback_in(model: &TimeChartModel, state: &ChartState, window: (f32, f32)) -> Option<(i32, f32)> {
    if model.spec().months.is_some() {
        return None;
    }
    let hour = state.playback.filter(|&hour| (model.first()..=model.hour()).contains(&hour)).unwrap_or(model.hour());
    let at = model.offset(hour)? as f32;
    (window.0..window.1).contains(&at).then_some((hour, at))
}

fn positive((lo, hi): (f32, f32)) -> (f32, f32) {
    (lo, if hi > lo { hi } else { lo.next_up() })
}

pub(crate) fn shift_for(hours_per_px: f32) -> u32 {
    let mut s = 0;
    while s < MAX_SHIFT && ((1u64 << s) as f32) < hours_per_px {
        s += 1;
    }
    s
}

fn lit<'a>(model: &TimeChartModel, state: &'a ChartState) -> Option<&'a RowKey> {
    match &state.over {
        Some(ChartTarget::Legend(k) | ChartTarget::Label(k)) if !model.hidden(k) => Some(k),
        _ => state.line.as_ref(),
    }
}

fn line_look(model: &TimeChartModel, paints: &Paints, key: &RowKey, state: &ChartState, cx: &Ctx<'_>) -> (Color, f32, f32, bool, bool) {
    let st = &cx.styles.time_chart;
    let spec = model.spec();
    let role = model.role(key);
    let colour = paints.line(model, key).resolve(cx.tokens);
    let lit = lit(model, state);
    let fill = spec.followed.as_ref() == Some(key) || lit == Some(key);
    let top = lit.map_or_else(|| spec.emphasis && followed(model, key), |active| active == key);
    let resting = lit.is_none() && !top && spec.emphasis && spec.form == Form::Lines && spec.followed.as_ref().is_some_and(|f| !model.hidden(f) && model.has_line(f));
    let width = cx.stroke(if top {
        st.focus_stroke
    } else if spec.form != Form::Lines && role == Role::Ceiling {
        st.overlay_stroke
    } else if resting {
        st.rest_stroke
    } else {
        st.series_stroke
    });
    let mut opacity = 1.0;
    if lit.is_some_and(|f| f != key) {
        opacity *= st.dim_opacity;
    } else if resting {
        opacity *= st.follow_rest_opacity;
    }
    let area = spec.area && !matches!(role, Role::Ceiling | Role::Comparison) && (spec.followed.is_none() || fill);
    (colour, width, opacity, area, top)
}

fn readout_of(model: &TimeChartModel, body: Rect, cx: &Ctx<'_>) -> Option<Readout> {
    let st = &cx.styles.time_chart;
    let spec = model.spec();
    let size = |k: &RowKey| valued(model.answer(k, model.hour()), Scale::Linear).map_or(f32::NEG_INFINITY, |(_, v)| v.abs());
    let key = spec.followed.as_ref().filter(|f| !model.hidden(f) && model.has_line(f)).or_else(|| model.visible_keys().filter(|k| !matches!(model.role(k), Role::Tail | Role::Part)).max_by(|a, b| size(a).total_cmp(&size(b))))?;
    let (printed, heard) = said_last(model, key).map_or_else(|| (widget_core::missing::BLANK_VALUE.to_owned(), widget_core::missing::BLANK_VALUE.to_owned()), |s| s.node());
    let words = format!("{} \u{b7} {}", name_of(model.name(key)).drawn, spec.measure);
    let figure = cx.shape(&printed, st.readout_figure_font, None);
    let said = cx.fit_label(&words, st.readout_name_font, (body.width() - figure.width - st.end_label_offset).max(0.0));
    let spoken = format!("{words}, {heard}");
    Some(Readout { rect: body, figure, said, spoken, stamp: Stamp::fresh() })
}

pub(crate) fn drawn_in(model: &TimeChartModel, key: &RowKey, (lo, hi): (f32, f32)) -> bool {
    let Some(trace) = model.trace(key) else { return false };
    let held = trace.scaled(Scale::Linear).range(lo.max(0.0) as u64, (hi.max(0.0) as u64).saturating_add(1), 0);
    held.has_value() && (held.drawn_min() != 0.0 || held.drawn_max() != 0.0)
}

fn set_figures(labels: &mut [EndLabel], before: &[EndLabel], format: &widget_core::Format, (carried, used): (&[(String, f32)], &mut Vec<(String, f32)>), cx: &Ctx<'_>) {
    let st = &cx.styles.time_chart;
    let font = |l: &EndLabel| if l.strong { st.end_label_focus_font } else { TypeRole::Data };
    let figure = |l: &EndLabel| figure_of(l.reading.as_ref());
    let values: Vec<widget_core::Fixed> = labels.iter().filter_map(figure).collect();
    if values.is_empty() {
        return;
    }
    let forms = widget_core::format::set_forms(&values, format);
    let texts = |form: &widget_core::format::Shared| -> Vec<Option<String>> { labels.iter().map(|l| figure(l).filter(|_| !at_least(l.reading.as_ref())).and_then(|v| widget_core::format::format_shared(v, format, form).ok())).collect() };
    let shaped: std::cell::RefCell<Vec<(String, TypeRole, ShapedText)>> = std::cell::RefCell::new(Vec::new());
    let shape = |l: &EndLabel, text: &str| -> ShapedText {
        if let Some(b) = before.iter().find(|b| b.key == l.key && b.drawn == text && b.strong == l.strong) {
            return b.value.clone();
        }
        if let Some((.., t)) = shaped.borrow().iter().find(|(t, f, _)| t == text && *f == font(l)) {
            return t.clone();
        }
        let t = cx.shape(text, font(l), None);
        shaped.borrow_mut().push((text.to_owned(), font(l), t.clone()));
        t
    };
    let widest = |texts: &[Option<String>]| texts.iter().zip(labels.iter()).filter_map(|(t, l)| t.as_ref().map(|t| shape(l, t).width)).fold(0.0f32, f32::max);
    let reach = labels.iter().filter_map(|l| valued(l.reading.clone(), Scale::Linear)).fold((0.0f64, 0.0f64), |(lo, hi), (_, v)| (lo.min(f64::from(v)), hi.max(f64::from(v))));
    let (room, widths) = widest_value_from(&value_texts(Form::Lines, format, reach), cx, carried);
    *used = widths;
    let first_compact = forms.iter().position(widget_core::format::Shared::compacted).unwrap_or(forms.len().saturating_sub(1));
    let chosen = forms.iter().map(|form| texts(form)).enumerate().find(|(at, t)| *at >= first_compact || widest(t) <= room).map_or_else(|| texts(&forms[forms.len() - 1]), |(_, t)| t);
    let placed: Vec<Option<(String, ShapedText)>> = labels.iter().zip(chosen).map(|(l, text)| figure(l).map(|_| text.unwrap_or_else(|| l.drawn.clone())).map(|text| { let value = shape(l, &text); (text, value) })).collect();
    for (l, placed) in labels.iter_mut().zip(placed) {
        let Some((text, value)) = placed else { continue };
        l.width += value.width - l.value.width;
        l.value = value;
        l.drawn = text;
    }
}

fn at_least(reading: Option<&Answer>) -> bool {
    matches!(reading, Some(Answer::At { value: widget_core::Value::Partial { bound: widget_core::Bound::AtLeast, .. }, .. }))
}

fn figure_of(reading: Option<&Answer>) -> Option<widget_core::Fixed> {
    match reading {
        Some(Answer::At { value, .. }) => value.measured().or_else(|| value.is_zero().then_some(widget_core::Fixed::ZERO)),
        _ => None,
    }
}

fn seen_in(model: &TimeChartModel, key: &RowKey, form: Form, (lo, hi): (f32, f32)) -> bool {
    if form != Form::Lines && model.role(key) != Role::Ceiling {
        return drawn_in(model, key, (lo, hi));
    }
    model.trace(key).is_some_and(|t| t.scaled(Scale::Linear).range(lo.max(0.0) as u64, (hi.max(0.0) as u64).saturating_add(1), 0).has_value())
}

fn ties(labels: Vec<EndLabel>, held: &[RowKey], widest: f32, steady: impl Fn(&RowKey) -> bool, cx: &Ctx<'_>) -> Vec<EndLabel> {
    let st = &cx.styles.time_chart;
    let swatch_w = cx.styles.legend.swatch + cx.styles.legend.swatch_gap;
    let name_font = |strong: bool| if strong { st.end_label_focus_font } else { st.end_label_font };
    let value_font = |strong: bool| if strong { st.end_label_focus_font } else { TypeRole::Data };
    let calm: Vec<bool> = labels.iter().map(|l| steady(&l.key)).collect();
    let still_width = |(l, &calm): (&EndLabel, &bool)| {
        if l.strong == calm {
            return l.width;
        }
        let name = l.name.as_ref().map_or(0.0, |n| cx.shape(&l.full_name, name_font(calm), None).width - n.width);
        l.width + name + cx.shape(&l.drawn, value_font(calm), None).width - l.value.width
    };
    let alike = |a: usize, b: usize| {
        let (x, y) = (&labels[a], &labels[b]);
        x.drawn == y.drawn && x.sample == y.sample && x.value_ink == y.value_ink && calm[a] == calm[b] && x.art.is_some() == y.art.is_some()
    };
    let held_column = labels.iter().zip(&calm).map(still_width).fold((st.end_label_min_column - st.end_label_offset - st.end_label_pad).max(0.0), f32::max);
    let widest = widest.min(held_column);
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in 0..labels.len() {
        match groups.iter_mut().find(|g| alike(g[0], i)) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    let was = |l: &EndLabel| held.iter().position(|k| *k == l.key).unwrap_or(usize::MAX);
    let mut slots: Vec<Option<EndLabel>> = labels.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(slots.len());
    for g in groups {
        let calm = calm[g[0]];
        let mut members: Vec<EndLabel> = g.iter().filter_map(|&i| slots[i].take()).collect();
        if members.len() <= 1 {
            out.extend(members);
            continue;
        }
        members.sort_by_key(|m| was(m));
        let n = members.len() as f32;
        let anchor = Tween::new(members.iter().map(|m| m.anchor.from).sum::<f32>() / n, members.iter().map(|m| m.anchor.to).sum::<f32>() / n);
        let face = members.iter().position(|m| m.strong != calm).unwrap_or(0);
        let (strong, value_w) = (members[face].strong, members[face].value.width);
        let opacity = members.iter().map(|m| m.opacity).fold(0.0, f32::max);
        let calm_value = members.iter().find(|m| m.strong == calm).map_or_else(|| cx.shape(&members[0].drawn, value_font(calm), None).width, |m| m.value.width);
        let joined = members.iter().map(|m| m.full_name.as_str()).collect::<Vec<_>>().join(" \u{b7} ");
        let sample = if members[0].sample.is_some() { st.end_label_sample + st.end_label_inner_gap } else { 0.0 };
        let merged = if let Some(art) = &members[0].art {
            (art.is_flag() && members.iter().all(|m| m.name.is_none())).then(|| (None, st.end_label_art * n + sample + value_w))
        } else {
            let calm_name = cx.shape(&joined, name_font(calm), None);
            let fits = swatch_w * n + sample + calm_name.width + st.end_label_inner_gap + calm_value <= widest;
            let name = if strong == calm { calm_name } else { cx.shape(&joined, name_font(strong), None) };
            let width = swatch_w * n + sample + name.width + st.end_label_inner_gap + value_w;
            fits.then_some((Some(name), width))
        };
        match merged {
            Some((name, width)) => {
                let mut rest = members.split_off(1);
                let mut one = members.remove(0);
                if let Some(lit) = face.checked_sub(1).map(|i| &mut rest[i]) {
                    one.strong = lit.strong;
                    one.value = std::mem::take(&mut lit.value);
                }
                for m in rest {
                    match m.art {
                        Some(flag) => one.flags.push(flag),
                        None => one.also.push(m.colour),
                    }
                    one.with.push(m.key);
                }
                if name.is_some() {
                    one.name = name;
                }
                one.full_name = joined;
                one.width = width;
                one.anchor = anchor;
                one.opacity = opacity;
                out.push(one);
            }
            None => out.extend(members.into_iter().map(|m| EndLabel { anchor, ..m })),
        }
    }
    out
}

fn since(model: &TimeChartModel) -> Option<String> {
    let parts: Vec<&RowKey> = model.visible_keys().filter(|k| !matches!(model.role(k), Role::Tail | Role::Ceiling | Role::Part)).collect();
    let whole = |k: &RowKey| valued(model.answer(k, model.hour()), Scale::Linear).is_some_and(|(_, v)| v != 0.0);
    let [held] = parts.iter().copied().filter(|k| whole(k)).collect::<Vec<_>>()[..] else { return None };
    let covered = model.covered();
    let mut from = 0u64;
    for trace in parts.iter().filter(|k| **k != held).filter_map(|k| model.trace(k)) {
        let quiet = |a: u64| {
            let s = trace.scaled(Scale::Linear).range(a, covered, 0);
            !s.has_value() || (s.drawn_min() == 0.0 && s.drawn_max() == 0.0)
        };
        let (mut lo, mut hi) = (0u64, covered);
        while lo < hi {
            let mid = lo.midpoint(hi);
            if quiet(mid) { hi = mid } else { lo = mid + 1 }
        }
        from = from.max(lo);
    }
    (from > 0 && from < model.covered()).then(|| widget_core::date::game_date(model.hour_of(from)).map(|d| format!("{} {SINCE} {}", name_of(model.name(held)).drawn, widget_core::date::format_date(d))))?
}

pub(crate) fn followed(model: &TimeChartModel, key: &RowKey) -> bool {
    let Some(selected) = &model.spec().followed else { return false };
    if selected == key {
        return true;
    }
    let pair = matches!(
        (model.role(selected), model.role(key)),
        (Role::Primary, Role::Comparison | Role::Ceiling) | (Role::Comparison | Role::Ceiling, Role::Primary)
    );
    model.spec().form == Form::Lines && pair && model.paint(key) == model.paint(selected) && model.art(key) == model.art(selected)
}

fn stroke_key(model: &TimeChartModel, cx: &Ctx<'_>) -> Vec<LegendEntry> {
    let st = &cx.styles.time_chart;
    let ink = cx.ink(cx.styles.legend.ink);
    let meaning = |second: bool| {
        let mut ends = model.listed().filter(|k| !matches!(model.role(k), Role::Tail | Role::Part) && matches!(model.role(k), Role::Comparison | Role::Ceiling) == second).map(|k| name_of(model.name(k)).drawn.rsplit_once(" \u{b7} ").map(|(_, end)| end.to_owned()));
        let first = ends.next().flatten()?;
        ends.all(|e| e.as_deref() == Some(first.as_str())).then_some(first)
    };
    let Some(dashed) = meaning(true) else { return Vec::new() };
    let solid = meaning(false).map(|solid| LegendEntry { pattern: widget_core::paint::Pattern::Stroke, ..LegendEntry::new(solid, ink) });
    solid.into_iter().chain(std::iter::once(LegendEntry { dash: Some((st.paired_dash, st.paired_gap)), ..LegendEntry::new(dashed, ink) })).collect()
}

fn spoken(model: &TimeChartModel, key: &RowKey, name: Option<String>) -> Spoken {
    let name = name.unwrap_or_else(|| name_of(model.name(key)).spoken);
    match said_last(model, key) {
        Some(said) => {
            let (printed, spoken) = said.node();
            let spoken = said.span.map_or_else(|| spoken.clone(), |(a, z)| format!("{spoken}, {}", widget_core::date::format_date_range(a, z)));
            Spoken { name, printed, spoken, hour: Some(said.at), shown: Some(said.shown()) }
        }
        None => Spoken { name, printed: String::new(), spoken: widget_core::missing::BLANK_VALUE.into(), hour: None, shown: None },
    }
}

pub const SINCE: &str = "Since";
pub(crate) const LOG_SCALE: &str = "Log Scale";
fn log_shown(model: &TimeChartModel, zoom: Option<Zoom>) -> bool {
    let spec = model.spec();
    if !(spec.log && spec.form == Form::Lines && spec.axis.full.is_none() && spec.months.is_none()) {
        return false;
    }
    let window = window_of(model, zoom);
    let shift = shift_for(window.1 - window.0).max(model.floor());
    crate::facts::positive_extent(model, window, shift).is_some()
}

pub fn foot(model: &TimeChartModel, state: &ChartState) -> widget_core::frame::Foot {
    use widget_core::frame::{Foot, Phrase, Scope, Total};
    let spec = model.spec();
    if spec.months.is_some() {
        return Foot::total(crate::months::total(model, state.drill, window_of(model, state.zoom)).filter(|_| model.keys().len() > 0));
    }
    let unit = spec.unit.as_deref();
    let line_unit = unit.map(|unit| match spec.measure.strip_suffix(unit) {
        Some(prefix) if prefix.ends_with(' ') => spec.measure.as_ref(),
        _ => unit,
    });
    let scope = |phrases: Vec<Phrase>| (!phrases.is_empty()).then(|| Scope::of(phrases));
    if spec.split && spec.form == Form::Lines && model.has_parts() {
        return Foot { scope: scope(line_unit.map(Phrase::said).into_iter().collect()), ..Foot::default() };
    }
    match spec.form {
        Form::Stacked if percents(&spec.format) => Foot::default(),
        Form::Stacked => Foot::total(Some(Total { value: crate::facts::stack_total(model), format: spec.format.clone(), unit: spec.unit.clone(), out: None })),
        Form::Share => Foot { scope: scope(unit.map(|u| Phrase::ShareOf(u.into())).into_iter().chain(since(model).map(Phrase::said)).collect()), ..Foot::default() },
        Form::Lines => Foot { scope: scope(line_unit.into_iter().chain(log_shown(model, state.zoom).then_some(LOG_SCALE)).map(Phrase::said).collect()), ..Foot::default() },
    }
}

fn valued(answer: Option<Answer>, scale: Scale) -> Option<(i32, f32)> {
    match answer? {
        Answer::At { hour, value } => Some((hour, scale.point(value.measured()?.plotted())?)),
        Answer::Listed { .. } | Answer::Absent { .. } | Answer::Dark { .. } | Answer::Held { .. } => None,
    }
}

fn last_drawn(model: &TimeChartModel, key: &RowKey) -> Option<f32> {
    let held = model.trace(key)?.scaled(Scale::Linear).range(0, model.covered(), 0);
    held.has_value().then_some(held.last)
}

fn head_of(model: &TimeChartModel, next: Option<&TimeChartModel>, key: &RowKey, shift: u32, shown: Option<Shown>, scale: Scale) -> Option<Head> {
    let trace = model.trace(key)?.scaled(scale);
    let at = model.covered().checked_sub(1)?;
    let (_, v) = valued(model.answer(key, model.hour()), scale)?;
    let head = at as f32;
    let last = end_piece(trace, shift, at >> shift, head, true).filter(|p| p.sum.has_value());
    let from = last.map_or(Point::new(head, v), |p| Point::new(p.x, p.sum.last));
    let now = Point::new(head, v);
    let step = model.spec().interpolation == Interpolation::Step;
    let next = next
        .filter(|n| glides(model, n, key))
        .and_then(|n| {
            let na = n.covered().checked_sub(1)?;
            let (_, ny) = valued(n.answer(key, n.hour()), scale)?;
            let y = if step { v } else { ny };
            Some(Point::new((i64::from(n.hour_of(na)) - i64::from(model.origin())) as f32, y))
        })
        .unwrap_or(now);
    Some(Head { from, now, next, shown: shown? })
}

fn percents(format: &widget_core::Format) -> bool {
    use widget_core::Format;
    match format {
        Format::Percent2 | Format::RecordedPercent(_) | Format::Share | Format::WholePercent => true,
        Format::Number(n) => n.percent != widget_core::format::Percent::No,
        _ => false,
    }
}

pub fn stacks(model: &TimeChartModel, body: Rect, cx: &Ctx<'_>) -> bool {
    let spec = model.spec();
    spec.form == Form::Share && !percents(&spec.format) && !spec.split && spec.months.is_none() && widget_core::natural::tall(&cx.styles.frame, body.height())
}

pub fn layout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, TimeChart>>) -> ChartLayout {
    if !stacks(model, body, cx) {
        return layout_from(model, next, state, body, cx, previous, Plot::ONLY);
    }
    let half = f32::midpoint(cx.styles.frame.body_pad_top, 0.0);
    let mid = (body.y0 + f32::midpoint(body.height(), 0.0)).round();
    let (high, low) = (Rect::new(body.x0, body.y0, body.x1, mid - half), Rect::new(body.x0, mid + half, body.x1, body.y1));
    let shares = Plot { lower_plot_bottom: Some(body.y1), ..Plot::ONLY };
    let mut above = layout_from(model, next, state, high, cx, previous, shares);
    let low = low.translate(0.0, above.body.y1 - high.y1);
    let counts = Plot { shared_legend: above.legend.is_some() && above.legend_hidden.is_none(), ..Plot::UNDER };
    let mut under = layout_from(model, next, state, low, cx, None, counts);
    let widest = |a: &ChartLayout, b: &ChartLayout| ((a.plot.x0 - body.x0).max(b.plot.x0 - body.x0), (body.x1 - a.plot.x1).max(body.x1 - b.plot.x1));
    let margins = widest(&above, &under);
    if shares.aligned(&above, body).margins != margins {
        above = layout_from(model, next, state, high, cx, None, Plot { margins, ..shares });
    }
    if counts.aligned(&under, body).margins != margins {
        under = layout_from(model, next, state, low, cx, None, Plot { margins, ..counts });
    }
    above.under = Some(Box::new(under));
    above
}

struct Prior<'p> {
    model: &'p TimeChartModel,
    state: &'p ChartState,
    layout: ChartLayout,
    extends: bool,
    still: bool,
    heads: bool,
}

#[expect(clippy::too_many_lines, reason = "the layout places every part of the chart from one set of measurements, in painter's order, and carries forward what the previous layout already made")]
fn layout_from(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, TimeChart>>, stacked: Plot) -> ChartLayout {
    let paints = Paints::of(model, cx);
    let prior = previous.map(|p| {
        let (extends, still) = model.steps_from(p.model);
        let next_same = match (p.next, next) {
            (None, None) => true,
            (Some(a), Some(b)) => b.steps_from(a).1,
            _ => false,
        };
        Prior { model: p.model, state: p.state, extends: extends && p.model.spec == model.spec && p.model.looks == model.looks && model.coverage_extends(p.model), still, heads: still && next_same, layout: p.layout }
    });
    let mut prior = prior;
    let jump = prior.as_ref().is_none_or(|p| jumped(p.model, model, cx.tokens.followers.rank_cue.jump_hour_count));
    let st: &TimeChartStyle = &cx.styles.time_chart;
    let spec = model.spec();
    let form = stacked.form.unwrap_or(spec.form);
    if spec.split && form == Form::Lines && spec.months.is_none() && model.has_parts() {
        return crate::panels::layout(model, state, body, cx, prior.map(|p| p.layout), jump);
    }
    let small = body.width() <= st.small_width || body.height() <= st.small_height;
    let narrow = body.width() <= st.small_width;
    let keys: Vec<RowKey> = model.visible_keys().filter(|k| model.role(k) != Role::Part).cloned().collect();
    let head = model.covered().saturating_sub(1) as f32;

    let mut markers_all = model.marker_hours();
    markers_all.sort_by_key(|m| m.hour);
    let marker_gap_spans = model.marker_gap_spans();
    let lane_h = if marker_gap_spans.is_empty() && (markers_all.is_empty() || spec.ruled) { 0.0 } else if small { st.marker_lane_small } else { st.marker_lane };
    let columns = months::Columns::of(model, state.drill);
    let axis_rows = if stacked.dates() { spec.months.map_or(1, |_| months::rows(columns, cx)) } else { 0 };
    let axis_top = body.y1 - st.x_axis_height * f32::from(axis_rows);
    let bottom = axis_top - lane_h;

    let window = window_of(model, state.zoom);
    let window_next = next.map_or(window, |n| window_of(n, state.zoom));
    let mut spokens: Vec<Spoken> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            let now = model.answer(key, model.hour());
            match prior.as_mut().filter(|p| p.extends).and_then(|p| p.layout.lines.get_mut(index)).filter(|b| &b.key == key) {
                Some(b) if b.now == now => std::mem::take(&mut b.spoken),
                Some(b) => spoken(model, key, Some(std::mem::take(&mut b.spoken.name))),
                None => spoken(model, key, None),
            }
        })
        .collect();
    let mut labels: Vec<EndLabel> = Vec::new();
    let carried_widths = prior.as_ref().map(|p| p.layout.figure_widths.clone()).unwrap_or_default();
    let mut figure_widths = Vec::new();
    let in_view = window.1 >= head;
    let compact_stack = spec.months.is_none() && in_view && body.width() < cx.styles.frame.compact_width
        && stacked.interactive() && (spec.end_labels || (form == Form::Stacked && (spec.ruled || spec.headline_fact.is_some())));
    let compact_shares = if compact_stack && form == Form::Share { crate::facts::share_texts(model, model.visible_keys()) } else { Vec::new() };
    let headline = spec.headline_fact.as_ref().filter(|_| in_view).and_then(|label| {
        let (fact, value) = model.fact_at("", model.hour()).into_iter().find(|(fact, _)| fact.label == *label)?;
        let text = widget_core::format::format_value(&value, &fact.format, &Default::default()).ok()?;
        cx.fit_entire(&format!("{} {}", fact.label, text.drawn), TypeRole::FigureStrong, body.width())
    });
    if spec.end_labels && in_view && spec.months.is_none() && !compact_stack {
        let lone = keys.iter().filter(|k| !matches!(model.role(k), Role::Tail | Role::Part)).count() == 1;
        let bands = bands_at(model, form == Form::Share, model.hour(), false);
        let shares = if form == Form::Share { crate::facts::share_texts(model, model.visible_keys()) } else { Vec::new() };
        for (i, k) in keys.iter().enumerate() {
            if model.role(k) == Role::Tail {
                continue;
            }
            let p = model.answer(k, model.hour());
            let v = match (valued(p.clone(), Scale::Linear), &p) {
                (Some((_, v)), _) => v,
                (None, Some(Answer::Listed { .. })) if form == Form::Lines => match last_drawn(model, k) {
                    Some(v) => v,
                    None => continue,
                },
                _ => continue,
            };
            let anchor_now = match form {
                Form::Lines => v,
                Form::Stacked | Form::Share if model.role(k) == Role::Ceiling => v,
                Form::Stacked | Form::Share => match bands[i] {
                    Some((a, z)) if z > a => f32::midpoint(a, z),
                    Some((a, _)) if drawn_in(model, k, window) => a,
                    _ => continue,
                },
            };
            let gliding = (form == Form::Lines || model.role(k) == Role::Ceiling) && spec.interpolation == Interpolation::Linear;
            let next_v = next.filter(|n| gliding && glides(model, n, k)).and_then(|n| valued(n.answer(k, n.hour()), Scale::Linear)).map_or(anchor_now, |(_, y)| y);
            let before = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.labels.iter().find(|e| &e.key == k));
            let printed = shares.iter().find(|(key, _)| key == k).map_or_else(|| spokens[i].printed.clone(), |(_, share)| share.clone());
            let drawn = match &p {
                Some(Answer::At { value, .. }) if form != Form::Share => match widget_core::format::format_value(value, &spec.format, &widget_core::format::FormatOptions { compact: true, ..Default::default() }) {
                    Ok(f) => f.drawn,
                    Err(_) => printed.clone(),
                },
                _ => printed.clone(),
            };
            let strong = lit(model, state).map_or_else(|| spec.emphasis && followed(model, k), |active| active == k);
            let figured = form != Form::Share && figure_of(p.as_ref()).is_some();
            let (value, value_ink) = match before.filter(|e| e.reading == p && e.printed == printed && e.drawn == drawn && e.strong == strong) {
                Some(e) => (e.value.clone(), e.value_ink),
                None if figured => (ShapedText::default(), cx.ink(if v < 0.0 { st.negative_value_ink } else { st.value_ink })),
                None => (cx.shape(&drawn, if strong { st.end_label_focus_font } else { TypeRole::Data }, None), cx.ink(if v < 0.0 { st.negative_value_ink } else { st.value_ink })),
            };
            let sample = paints.paired.then(|| paints.dash(k, st).map_or(Sample::Solid, Sample::Dashed));
            let full_name = before.filter(|e| e.with.is_empty()).map_or_else(|| name_of(model.name(k)).drawn, |e| e.full_name.clone());
            let full_name = if lone && spec.bands.iter().any(|b| b.label.is_some()) {
                let held = spec.bands.iter().find(|b| (b.min.plotted().min(b.max.plotted())..=b.min.plotted().max(b.max.plotted())).contains(&v)).and_then(|b| b.label.as_deref());
                held.map_or_else(|| name_of(model.name(k)).drawn, str::to_owned)
            } else {
                full_name
            };
            let colour = paints.line(model, k).resolve(cx.tokens);
            let opacity = if lit(model, state).is_some_and(|lit| lit != k) { st.dim_opacity } else { 1.0 };
            labels.push(EndLabel { key: k.clone(), colour, also: Vec::new(), with: Vec::new(), flags: Vec::new(), strong, value_only: false, sample, art: None, unshown: None, full_name, name: None, width: value.width, value, value_ink, opacity, anchor: Tween::new(anchor_now, next_v), shown: spokens[i].shown.unwrap_or(Shown::Missing), name_room: f32::INFINITY, reading: p, printed, drawn, who: Stamp::fresh(), stamp: Stamp::fresh() });
        }
        let before = prior.as_ref().filter(|p| p.extends).map(|p| p.layout.labels.as_slice()).unwrap_or_default();
        if form != Form::Share {
            set_figures(&mut labels, before, &spec.format, (&carried_widths, &mut figure_widths), cx);
        }
    }
    let month_colours: Vec<(Color, f32)> = if spec.months.is_some() {
        keys.iter()
            .map(|k| {
                let (colour, _, opacity, ..) = line_look(model, &paints, k, state, cx);
                (colour, opacity)
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut month_before: Option<months::Before> = None;
    let month_cols = spec.months.map(|_| {
        let shown = months::shown_for(columns, months::months_shown(model, window));
        let taken = prior.as_mut().and_then(|p| p.layout.months.take().map(|m| (m, p.extends, p.model.hour())));
        let mut prior_years = Vec::new();
        let kept = taken.and_then(|(m, extends, hour)| {
            let same = m.columns == columns;
            let stamps = if same { m.cols.iter().map(|c| (c.month, c.stamp)).collect() } else { Vec::new() };
            let reuse = extends && m.colours == month_colours;
            if same && columns == months::Columns::Years {
                prior_years.clone_from(&m.cols);
            }
            let monthly = m.months.unwrap_or(m.cols);
            month_before = Some(months::Before { slots: if same { m.slots } else { Vec::new() }, labels: m.labels, stamps, totals: m.totals });
            reuse.then_some((monthly, hour))
        });
        let monthly = months::columns(model, shown, &month_colours, kept);
        match columns {
            months::Columns::Years => (months::years(model, &monthly, &month_colours, &prior_years), Some(monthly)),
            months::Columns::Months | months::Columns::Year(_) => (monthly, None),
        }
    });
    let unread_key = false;
    let placed = spec.placed.shown(widget_core::paint::wide(body, cx));
    let legend_frame = match (placed, stacked.lower_plot_bottom) {
        (LegendAt::Bottom, Some(bottom)) => body.with_y(body.y0, bottom),
        _ => body,
    };
    let side_w = if placed == LegendAt::Side {
        let named: Vec<LegendEntry> = model.listed().filter(|k| model.role(k) != Role::Tail).map(|k| LegendEntry::new(name_of(model.name(k)).drawn, scene_marks::Color::TRANSPARENT)).collect();
        widget_core::paint::legend_side_width(&named, cx).min(body.width())
    } else {
        0.0
    };
    let side_gap = cx.styles.legend.entry_gap;
    let legend_space = if placed == LegendAt::Side { (side_w, body.height()) } else { (body.width(), body.height()) };
    let strokes_named = spec.end_labels && in_view && spec.months.is_none() && widget_core::natural::page(&cx.styles.frame, (body.width(), body.height())) && labels.len() as f32 * (st.end_label_height + st.end_label_gap) <= body.height();
    let pattern_key: Vec<LegendEntry> = unread_key.then(|| months::unread_entry(cx)).into_iter().chain(if paints.paired && !strokes_named { stroke_key(model, cx) } else { Vec::new() }).collect();
    let legend_for = |keys: &[RowKey]| -> (Vec<ChartTarget>, Vec<LegendEntry>, f32, Option<Shown>) {
        let all: Vec<&RowKey> = keys.iter().filter(|k| model.role(k) != Role::Tail).collect();
        let n = all.len();
        if n == 0 && pattern_key.is_empty() {
            return (Vec::new(), Vec::new(), 0.0, None);
        }
        let size = |k: &RowKey| valued(model.answer(k, model.hour()), Scale::Linear).map(|(_, v)| f64::from(v.abs()).max(f64::MIN_POSITIVE));
        let mut entries: Vec<LegendEntry> = all
            .iter()
            .map(|k| {
                let dash = paints.dash(k, st);
                let pattern = if paints.paired && dash.is_none() { widget_core::paint::Pattern::Stroke } else { widget_core::paint::Pattern::Solid };
                let art = model.art(k).cloned();
                let mut name = name_of(model.name(k)).drawn;
                let mut flag_name = None;
                if compact_stack && (form != Form::Share || !model.hidden(k)) && let Some(Answer::At { value, .. }) = model.answer(k, model.hour())
                    && let Ok(text) = widget_core::format::format_value(&value, &spec.format, &widget_core::format::FormatOptions { compact: true, ..Default::default() })
                    && !text.drawn.is_empty()
                {
                    let reading = compact_shares.iter().find(|(key, _)| key == *k).map_or(text.drawn, |(_, share)| share.clone());
                    if art.as_ref().is_some_and(|a| a.is_flag() && a.why_missing().is_none()) {
                        flag_name = Some(name);
                        name = reading;
                    } else {
                        name = format!("{name} {reading}");
                    }
                }
                let entry = LegendEntry::new(name, paints.line(model, k).resolve(cx.tokens));
                LegendEntry { dash, pattern, art, flag_name, ..entry }.toggles(k.0.clone(), &spec.hidden).sized(size(k))
            })
            .collect();
        if compact_stack && spec.headline_fact.is_some() {
            entries.sort_by(|a, b| b.size.unwrap_or_default().total_cmp(&a.size.unwrap_or_default()));
        }
        let row_h = cx.styles.legend.row_height;
        let rows = |e: &[LegendEntry]| legend_rows_at(e, legend_space.0, None, placed, cx).len();
        let keyed = pattern_key.clone();
        let (fold_w, fold_h) = match (keyed.is_empty(), placed) {
            (false, LegendAt::Side) => (legend_space.0, legend_space.1 - row_h * keyed.len() as f32),
            (false, _) => {
                let taken: f32 = legend_places(&keyed, Rect::new(0.0, 0.0, f32::MAX, row_h), None, LegendAt::Top, cx).iter().map(|r| r.width() + cx.styles.legend.entry_gap).sum();
                (legend_space.0 - taken, legend_space.1)
            }
            (true, _) => legend_space,
        };
        let most = widget_core::paint::legend_lines(placed, fold_h, cx);
        let short = (spec.months.is_some() && narrow).then(|| usize::try_from(st.month_legend_narrow_count).unwrap_or(usize::MAX).max(1));
        let mut entries = widget_core::paint::legend_fold(entries, fold_w, widget_core::paint::Fold { lines: most, open: state.legend_open }, short, None, placed, cx);
        for entry in &mut entries {
            entry.size = None;
        }
        let folds = entries.last().is_some_and(|e| e.id.as_deref().is_some_and(widget_core::legend_toggle::is_more));
        let shown = if folds { entries.len() - 1 } else { n };
        let hidden = (shown < n).then(|| Shown::of(crate::facts::hidden(n - shown).look));
        let targets: Vec<ChartTarget> = entries.iter().take(shown).filter_map(|e| e.id.clone()).map(|id| ChartTarget::Legend(RowKey(id))).chain(folds.then_some(ChartTarget::LegendMore)).chain(unread_key.then_some(ChartTarget::Unread)).collect();
        let side_key = if placed == LegendAt::Side { keyed.len() } else { 0 };
        entries.extend(keyed);
        let cap = if state.legend_open { ((legend_space.1 / row_h).floor() as usize).max(1) } else { widget_core::paint::legend_room(most, placed, cx) + side_key };
        let h = rows(&entries).min(cap) as f32 * row_h;
        (targets, entries, h, hidden)
    };
    let lead = st.plot_pad_top;
    let labels_name = spec.end_labels && in_view && spec.months.is_none() && !compact_stack;
    let page = widget_core::natural::page(&cx.styles.frame, (body.width(), body.height()));
    let ends_early = |k: &RowKey| model.role(k) != Role::Tail && seen_in(model, k, form, window) && !seen_in(model, k, form, (window.1, window.1));
    let idle = |k: &RowKey| model.art(k).is_some_and(widget_core::Art::is_flag) && !followed(model, k) && !drawn_in(model, k, window);
    let keyable = |k: &RowKey| model.role(k) != Role::Part && !name_of(model.name(k)).drawn.is_empty() && ((form == Form::Lines && !idle(k)) || model.role(k) == Role::Ceiling || model.hidden(k) || drawn_in(model, k, window));
    let several = model.listed().filter(|k| keyable(k)).nth(1).is_some();
    let series_legend = (spec.legend && (several || spec.months.is_none())) || (!labels_name && several) || model.listed().any(|k| model.hidden(k)) || (page && form == Form::Lines && keys.iter().any(ends_early));
    let keys_every = series_legend && (spec.legend || !labels_name);
    let shows_legend = stacked.interactive() && (series_legend || !pattern_key.is_empty());
    let legend_inputs = |s: &ChartState| (s.line.clone(), s.legend_open);
    let listed: Vec<RowKey> = if shows_legend && series_legend { model.listed().filter(|k| keyable(k) && (spec.legend || !labels_name || model.hidden(k) || ends_early(k))).cloned().collect() } else { Vec::new() };
    let keyed_alike = |e: &[LegendEntry]| e.iter().filter_map(|e| e.id.as_deref()).eq(listed.iter().filter(|k| model.role(k) != Role::Tail).map(RowKey::as_str));
    let metrics = state.expanded && !compact_stack && body.height() >= cx.styles.frame.tile_height && in_view && form == Form::Lines && spec.months.is_none() && placed != LegendAt::Side
        && listed.iter().any(|k| model.art(k).is_some_and(|a| !a.is_flag()));
    let carried = prior
        .as_mut()
        .filter(|p| !metrics && p.layout.readings.is_empty() && !compact_stack && shows_legend && p.extends && p.layout.placed == placed && legend_inputs(p.state) == legend_inputs(state))
        .filter(|p| p.layout.legend.as_ref().is_some_and(|(rect, entries, _)| {
            p.layout.body.union(rect) == legend_frame
                && entries.iter().any(months::is_unread_entry) == unread_key
                && !entries.iter().any(|e| e.id.as_deref().is_some_and(widget_core::legend_toggle::is_more))
                && keyed_alike(entries)
        }))
        .and_then(|p| Some((p.layout.legend.take()?, p.layout.legend_hidden)));
    let (legend_keys, entries, legend_h, legend_hidden, mut carried) = match carried {
        Some(((rect, entries, hits), hidden)) => (Vec::new(), entries, rect.height(), hidden, Some(hits)),
        None if shows_legend => {
            let (k, e, h, hidden) = legend_for(&listed);
            (k, e, h, hidden, None)
        }
        None => (Vec::new(), Vec::new(), 0.0, None, None),
    };
    let readings = if metrics && legend_hidden.is_none() { legend_readings(model, &entries, body.width(), cx) } else { Vec::new() };
    let legend_h = if readings.is_empty() {
        legend_h
    } else {
        cx.ty(TypeRole::BodyStrong).line_height + cx.ty(TypeRole::FigureTotal).line_height + st.plot_pad_top
    };
    let shown_legend = !entries.is_empty();
    let full = body;
    let (body, legend_rect) = match placed {
        LegendAt::Side if shown_legend => (Rect::new(full.x0, full.y0, (full.x1 - side_w - side_gap).max(full.x0), full.y1), Rect::new(full.x1 - side_w, full.y0 + lead, full.x1, full.y0 + lead + legend_h)),
        LegendAt::Bottom if shown_legend => (full.with_y(full.y0, full.y1 - legend_h), legend_frame.with_y(legend_frame.y1 - legend_h, legend_frame.y1)),
        _ => (full, Rect::new(full.x0, full.y0, full.x1, full.y0 + legend_h)),
    };
    let lifted = full.y1 - body.y1;
    let axis_top = axis_top - lifted;
    let bottom = bottom - lifted;
    let fit = |top: f32, overhang: f32| capacity((top - f32::midpoint(st.end_label_height, 0.0), bottom.max(top + 1.0) + overhang), st.end_label_height, st.end_label_gap);
    let strip = if headline.is_some() {
        cx.ty(TypeRole::FigureStrong).line_height + st.rule_label_gap
    } else if spec.ruled && !markers_all.is_empty() {
        cx.ty(st.band_label_font).line_height + st.rule_label_gap
    } else {
        0.0
    };
    let top = body.y0 + if placed == LegendAt::Top || !shown_legend { legend_h } else { 0.0 } + lead + strip;
    let room = fit(top, st.end_label_overhang);
    let keyed = stacked.shared_legend || (keys_every && shown_legend && legend_hidden.is_none());
    let swatch_w = cx.styles.legend.swatch + cx.styles.legend.swatch_gap;
    let icons = labels.iter().all(|label| model.art(&label.key).is_some_and(|art| !art.is_flag() && !widget_core::art::missing(art, cx)));
    for label in &mut labels {
        label.art = model.art(&label.key).filter(|a| a.is_flag() || icons).cloned();
        let flagged = label.art.as_ref().is_some_and(widget_core::Art::is_flag);
        if label.art.is_some() && !flagged {
            label.sample = None;
        }
        if keyed && form == Form::Lines && !flagged {
            label.value_only = label.art.is_none();
            if !label.value_only {
                label.width += st.end_label_art;
            }
            continue;
        }
        label.unshown = label.art.as_ref().and_then(|a| widget_core::art::unshown(a, cx));
        label.width += if label.art.is_some() { st.end_label_art } else { swatch_w * label.swatches() as f32 };
        if label.sample.is_some() {
            label.width += st.end_label_sample + st.end_label_inner_gap;
        }
        let dotted = keyed && label.art.is_none() && form != Form::Lines;
        if !dotted && (label.art.is_none() || form == Form::Lines || !(small || keyed)) {
            let before = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.labels.iter().find(|e| e.key == label.key));
            let font = if label.strong { st.end_label_focus_font } else { st.end_label_font };
            let name = named(before, &label.full_name, f32::INFINITY, label.strong).unwrap_or_else(|| cx.shape(&label.full_name, font, None));
            label.width += name.width + st.end_label_inner_gap;
            label.name = Some(name);
        }
    }
    let flagged_name = |l: &EndLabel| l.name.is_some() && l.art.as_ref().is_some_and(widget_core::Art::is_flag);
    let column = labels.iter().map(|l| l.width).fold(st.end_label_offset + st.end_label_pad, |widest, width| widest.max(st.end_label_offset + width + st.end_label_pad));
    if form == Form::Lines && labels.len() > room && column > body.width() * st.end_label_max_ratio {
        for l in labels.iter_mut().filter(|l| l.art.is_some() && !flagged_name(l)) {
            if let Some(n) = l.name.take() {
                l.width -= n.width + st.end_label_inner_gap;
            }
        }
    }
    let flagged_names: Vec<&str> = labels.iter().filter(|l| flagged_name(l)).map(|l| l.full_name.as_str()).collect();
    let mut least = cx.least_widths(&flagged_names, st.end_label_font).into_iter();
    let widest = labels.iter().map(|l| if flagged_name(l) { l.width - l.name.as_ref().map_or(0.0, |n| n.width) + least.next().unwrap_or(0.0) } else { l.width }).fold(0.0f32, f32::max);
    let names_fit = cx.names && (st.end_label_offset + widest + st.end_label_pad).ceil() <= (body.width() - st.y_axis_min_width - cx.styles.frame.named_time_plot_least).min(body.width() * st.end_label_max_ratio);
    if !names_fit {
        for l in labels.iter_mut().filter(|l| flagged_name(l)) {
            if let Some(n) = l.name.take() {
                l.width -= n.width + st.end_label_inner_gap;
                l.name_room = 0.0;
            }
        }
    }
    if !keyed && form == Form::Lines {
        let widest_column = body.width() - st.y_axis_min_width - cx.styles.frame.time_plot_least - st.end_label_offset - st.end_label_pad;
        labels = ties(labels, &state.labels, widest_column, |k| spec.emphasis && followed(model, k), cx);
    }
    let label_order: Vec<RowKey> = labels.iter().flat_map(|l| std::iter::once(&l.key).chain(&l.with)).cloned().collect();
    let mut missing: Vec<RowKey> = if keys_every { Vec::new() } else { keys.iter().filter(|k| model.role(k) != Role::Tail && !labels.iter().any(|l| l.key == **k || l.with.contains(k)) && seen_in(model, k, form, window)).cloned().collect() };
    let keep = if labels.len() + missing.len() <= room { labels.len() } else if keys_every { room } else { fit(top, 0.0).saturating_sub(1) };
    if labels.len() > keep {
        let mut order: Vec<_> = labels.iter().enumerate().map(|(i, label)| {
            let selected = (lit(model, state).is_some_and(|k| *k == label.key || label.with.contains(k)), followed(model, &label.key));
            let size = valued(label.reading.clone(), Scale::Linear).map_or(f32::NEG_INFINITY, |(_, v)| v.abs());
            (i, selected, size)
        }).collect();
        order.sort_by(|(_, a, x), (_, b, y)| b.cmp(a).then(y.total_cmp(x)));
        if paints.paired {
            let mut seen = [0usize; 2];
            let mut turns: Vec<_> = order.into_iter().map(|(i, selected, size)| {
                let side = &mut seen[usize::from(matches!(labels[i].sample, Some(Sample::Dashed(_))))];
                *side += 1;
                (i, selected, size, *side)
            }).collect();
            turns.sort_by(|a, b| b.1.cmp(&a.1).then(a.3.cmp(&b.3)));
            order = turns.into_iter().map(|(i, selected, size, _)| (i, selected, size)).collect();
        }
        let mut kept = vec![false; labels.len()];
        for (i, _, _) in order.into_iter().take(keep) {
            kept[i] = true;
        }
        let mut k = kept.iter();
        let (shown, dropped): (Vec<EndLabel>, Vec<EndLabel>) = labels.into_iter().partition(|_| k.next().copied().unwrap_or(false));
        labels = shown;
        let at = |key: &RowKey| keys.iter().position(|k| k == key).unwrap_or(usize::MAX);
        missing.extend(dropped.into_iter().flat_map(|l| std::iter::once(l.key).chain(l.with)));
        missing.sort_by_key(|k| at(k));
    }
    missing.retain(|k| !name_of(model.name(k)).drawn.is_empty() && !(shown_legend && listed.contains(k)));
    let more_text = (!keys_every && !missing.is_empty() && room > 0).then(|| {
        let text = widget_core::paint::more_label(missing.len());
        prior.as_ref().and_then(|p| p.layout.label_more.as_ref()).filter(|m| m.keys.len() == missing.len()).map_or_else(|| cx.shape(&text, st.end_label_font, None), |m| m.text.clone())
    });
    let named = labels.iter().map(|l| l.width - l.value.width).fold(0.0f32, f32::max);
    let labelled = !labels.is_empty();
    let flags_named = labels.iter().any(flagged_name);
    let flagged_only = labels.iter().all(|l| l.value_only || l.art.as_ref().is_some_and(|art| art.is_flag() || l.name.is_none()));
    let keep = if flagged_only { cx.styles.frame.time_plot_least.max((body.width() * cx.styles.frame.plot_least_ratio).floor()) } else { cx.styles.frame.time_plot_least };
    let column_for = |value: f32| {
        if !labelled {
            return st.plot_right_pad;
        }
        let wanted = st.end_label_min_column.max((st.end_label_offset + named + value + st.end_label_pad).ceil());
        let wanted = if flags_named { wanted.min((body.width() * st.end_label_max_ratio).floor()).max(st.end_label_min_column) } else { wanted };
        widget_core::fit::label_beside(body.width() - st.y_axis_min_width, wanted, keep)
    };
    let span = window.1 - window.0;
    let floor = model.floor().max(next.map_or(0, TimeChartModel::floor));
    let shift_at = |left: f32, column: f32| shift_for(span / ((body.x1 - column).max(left + 1.0) - left).max(f32::MIN_POSITIVE)).max(floor);
    let guess = shift_at(body.x0 + st.y_axis_min_width.ceil(), column_for(0.0));
    let glide = (window.0.min(window_next.0), window.1.max(window_next.1));
    let log_asked = spec.log && form == Form::Lines && spec.axis.full.is_none() && spec.months.is_none();
    let log_on = log_asked && positive_extent(model, glide, guess).is_some();
    let measure = |shift: u32| {
        let both = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        };
        let extent = |m: &TimeChartModel, w: (f32, f32)| if log_on { positive_extent(m, w, shift) } else { data_extent(m, form, w, shift) };
        let all = both(extent(model, glide), next.and_then(|n| extent(n, window_next)));
        (all, all)
    };
    let month_extent = month_cols.as_ref().map(|(cols, _)| months::extent(cols));
    let (data, data_next) = match month_extent {
        Some(e) => (e, e),
        None => measure(guess),
    };
    let scale = if log_on { Scale::Log } else { Scale::Linear };
    let axis = match scale {
        Scale::Log => log_axis(data, &spec.axis, &spec.format, small, st),
        Scale::Linear => value_axis(data, &spec.axis, &spec.format, small, st),
    };
    if scale == Scale::Log {
        let floor = axis.lo as f32;
        for l in &mut labels {
            l.anchor = Tween::new(scale.point(l.anchor.from).unwrap_or(floor), scale.point(l.anchor.to).unwrap_or(floor));
        }
    }
    let tick_format = if form == Form::Share { widget_core::Format::Share } else { spec.format.clone() };
    let shown_ticks = apart(&axis.ticks, |v| scale.y(v), (axis.lo, axis.hi), bottom.max(top + 1.0) - top, cx.ty(st.tick_font).line_height);
    let ticks_kept = prior.as_ref().is_some_and(|p| p.extends && p.layout.y_ticks.iter().map(|t| t.0).eq(shown_ticks.iter().copied()));
    let y_ticks: Vec<(Decimal, ShapedText)> = match prior.as_mut().filter(|_| ticks_kept) {
        Some(p) => std::mem::take(&mut p.layout.y_ticks),
        None => {
            let mut labels = tick_labels(&shown_ticks, &tick_format);
            let counted = stacked.ns == Plot::UNDER.ns && stacked.form == Some(Form::Stacked);
            if let (true, Some(unit), Some(top)) = (counted, spec.unit.as_deref(), labels.last_mut()) {
                *top = format!("{top} {unit}");
            }
            shown_ticks.iter().zip(labels).map(|(d, label)| (*d, cx.shape(&label, st.tick_font, None))).collect()
        }
    };
    let widest = y_ticks.iter().map(|(_, t)| t.width).fold(0.0f32, f32::max);
    let value_slot = if !labelled {
        (Vec::new(), 0.0)
    } else {
        let texts = value_texts(form, &spec.format, (axis.lo, axis.hi));
        let kept = prior.as_ref().filter(|p| p.layout.value_slot.0 == texts).map(|p| p.layout.value_slot.1);
        let width = kept.unwrap_or_else(|| widest_value(&texts, cx));
        (texts, width)
    };
    let column = column_for(value_slot.1);
    let left = body.x0 + st.y_axis_min_width.max(widest + st.plot_gap).ceil().max(stacked.margins.0);
    let right = (body.x1 - column).min(full.x1 - stacked.margins.1).max(left + 1.0);
    let plot = Rect::new(left, top, right, bottom.max(top + 1.0));
    let px_per_hour = plot.width() / span;
    let months = month_cols.map(|(cols, monthly)| months::place(model, columns, cols, monthly, month_colours, &months::Room { plot, narrow }, month_before.take(), cx));
    let shift = shift_for(1.0 / px_per_hour.max(f32::MIN_POSITIVE)).max(floor);
    let hold = hold_hours(model, glide, shift);
    let union = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    };
    let (data, data_next) = if shift == guess || month_extent.is_some() {
        (data, data_next)
    } else {
        let (d, n) = measure(shift);
        (union(data, d), union(data_next, n))
    };
    let target = positive((axis.lo as f32, axis.hi as f32));
    let as32 = |d: Option<(f64, f64)>| d.map_or(target, |(a, b)| positive((scale.y(a as f32), scale.y(b as f32))));
    let key = match columns {
        months::Columns::Year(year) => AxisKey(stacked.domain().0.child(year)),
        _ => stacked.domain(),
    };
    let domain = Domain { key, target, data: Tween::new(as32(data), as32(data_next.or(data))) };
    let reach = span.max(window_next.1 - window_next.0).max(1.0) as u64;
    let grain = u64::from(BLOCK_HOURS).max(reach.next_power_of_two());
    let x_origin = ((window.0.max(0.0) as u64) / grain * grain) as f32;
    let label_x = plot.x1 + st.end_label_offset;
    let budget = (body.x1 - label_x).max(0.0);
    let flagged = |l: &EndLabel| l.art.as_ref().is_some_and(widget_core::Art::is_flag);
    let room_of = |l: &EndLabel| l.name.as_ref().map_or(0.0, |n| (budget - (l.width - n.width - st.end_label_inner_gap) - st.end_label_inner_gap).max(0.0));
    let set = cx.flag_set(labels.iter().filter(|l| flagged(l) && l.name.is_some()).map(|l| (l.full_name.as_str(), if l.width <= budget { f32::INFINITY } else { room_of(l) })), st.end_label_font);
    for l in &mut labels {
        if (l.width > budget || (flagged(l) && set == widget_core::ctx::FlagSet::Bare))
            && let Some(n) = l.name.take()
        {
            l.width -= n.width + st.end_label_inner_gap;
            let room = (budget - l.width - st.end_label_inner_gap).max(0.0);
            l.name = cx.fit_beside(&l.full_name, if l.strong { st.end_label_focus_font } else { st.end_label_font }, room, flagged(l), set);
            l.name_room = if l.name.is_some() { room } else { 0.0 };
            l.width += l.name.as_ref().map_or(0.0, |n| n.width + st.end_label_inner_gap);
        }
        l.width = l.width.min(budget);
        if let Some(p) = prior.as_ref().filter(|_| !jump)
            && let Some(e) = p.layout.labels.iter().find(|e| e.key == l.key)
        {
            label_stamps(model, p.model, l, e);
        }
    }
    if form != Form::Lines {
        labels.retain(|l| l.value_only || l.name.is_some() || l.art.is_some());
    }
    let mut label_lane = (top - f32::midpoint(st.end_label_height, 0.0), plot.y1 + st.end_label_overhang);
    let label_more = more_text.map(|text| {
        let rect = Rect::new(label_x, plot.y1 - st.end_label_height, (label_x + text.width).min(body.x1), plot.y1);
        label_lane.1 = rect.y0 - st.end_label_gap;
        let stamp = prior.as_ref().and_then(|p| p.layout.label_more.as_ref()).filter(|m| m.rect == rect && m.keys == missing && m.text == text).map_or_else(Stamp::fresh, |m| m.stamp);
        LabelMore { keys: missing, text, rect, stamp }
    });

    let gap_spans = model.gap_spans();
    let last_gap_end = gap_spans.iter().fold(0u64, |acc, g| {
        let end = g.last.map_or(model.covered(), |e| model.offset(e).map_or(model.covered(), |o| o.saturating_add(1)));
        acc.max(end)
    });
    let last_bucket_all = model.covered().saturating_sub(1) >> shift;
    let mut lines: Vec<LinePlace> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            let role = model.role(key);
            let unstacked = form == Form::Lines || role == Role::Ceiling;
            let (colour, width, opacity, area, top) = line_look(model, &paints, key, state, cx);
            let spoken = std::mem::take(&mut spokens[index]);
            let head_val = if unstacked && in_view { head_of(model, next, key, shift, spoken.shown, scale) } else { None };
            let now = model.answer(key, model.hour());
            let trace = model.trace(key).map(|t| t.scaled(scale));
            let points = trace.map_or(0, |t| t.count());
            let sparse = unstacked && !area && trace.is_some_and(|t| t.prefix_end() == 0 && t.count() <= u64::from(cx.styles.time_chart.sparse_point_count));
            let tail = if unstacked && !area && window.1 > window.0 && last_gap_end < model.covered() {
                head_val.filter(|h| h.now == h.next).and_then(|h| {
                    if sparse {
                        let stable_at = trace.and_then(|t| t.last()).map_or(0, |p| u64::from(p.at)).max(last_gap_end);
                        let anchor = stable_at as f32;
                        let has_prior = stable_at > last_gap_end && trace.is_some_and(|t| t.has_value_at(stable_at - 1));
                        (anchor < head || (window == window_next && has_prior)).then_some(Tail { anchor, bucket: stable_at, y: h.now.y, shown: h.shown })
                    } else if h.from.y == h.now.y {
                        let stable_at = trace.map_or(0, |t| t.prefix_end().max(t.last().map_or(0, |p| u64::from(p.at)))).max(last_gap_end);
                        let sb = stable_at >> shift;
                        let lo = (sb << shift) as f32;
                        let span_b = ((1u64 << shift) - 1) as f32;
                        if sb < last_bucket_all || lo + span_b <= head {
                            let ep = trace.and_then(|t| end_piece(t, shift, sb, head, true))?;
                            if ep.sum.has_value() && !ep.sum.breaks_after() && ep.sum.last == h.now.y && (ep.x < head || window == window_next) {
                                Some(Tail { anchor: ep.x, bucket: sb, y: h.now.y, shown: h.shown })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            LinePlace { index, key: key.clone(), role, lineage: model.lineage(key).unwrap_or_default(), colour, width, dash: paints.dash(key, st), opacity, area, sparse, points, tail, stamp: Stamp::fresh(), head: head_val, now, spoken, top }
        })
        .collect();
    let stack_key = Key::of((
        "stack",
        form == Form::Share,
        lines.iter().filter(|l| l.role != Role::Ceiling).map(|l| (l.lineage, l.colour.0, l.opacity.to_bits())).collect::<Vec<_>>(),
    ))
    .0;

    let bands: Vec<BandPlace> = spec
        .bands
        .iter()
        .map(|b| {
            let (a, z) = (b.min.plotted(), b.max.plotted());
            let (min, max) = if a <= z { (a, z) } else { (z, a) };
            let fill = match b.paint {
                Some(p) => p.resolve(cx.tokens).with_alpha(st.band_opacity),
                None => cx.ink(st.band_tint).with_alpha(st.band_alt_opacity),
            };
            let label = b.label.as_ref().map(|t| {
                prior
                    .as_ref()
                    .and_then(|p| p.layout.bands.iter().find(|x| x.label_text.as_deref() == Some(&**t)))
                    .and_then(|x| x.label.clone())
                    .unwrap_or_else(|| cx.shape(t, st.band_label_font, None))
            });
            BandPlace { min, max, fill, label, label_text: b.label.clone() }
        })
        .collect();
    let mut bands = bands;
    {
        let (lo, hi) = domain.shown_at_rest();
        let y_of = |v: f32| if hi > lo { plot.y1 - (v - lo) / (hi - lo) * plot.height() } else { plot.y1 };
        let mut captions: Vec<(f32, f32)> = Vec::new();
        for band in &mut bands {
            let Some(label) = &band.label else { continue };
            let (top, bottom) = (y_of(band.max), y_of(band.min));
            let half = f32::midpoint(label.ascent + label.descent, 0.0);
            let (a, z) = (f32::midpoint(top, bottom) - half, f32::midpoint(top, bottom) + half);
            if !small && (bottom - top).abs() >= st.band_label_min_height && !captions.iter().any(|&(ca, cz)| a < cz && z > ca) {
                captions.push((a, z));
            } else {
                band.label = None;
            }
        }
    }
    let thresholds: Vec<ThresholdPlace> = spec
        .thresholds
        .iter()
        .map(|t| {
            let colour = t.paint.map_or_else(|| cx.ink(st.threshold_rule), |p| p.resolve(cx.tokens));
            let label = t.label.as_ref().map(|s| {
                prior
                    .as_ref()
                    .and_then(|p| p.layout.thresholds.iter().find(|x| x.label_text.as_deref() == Some(&**s)))
                    .and_then(|x| x.label.clone())
                    .unwrap_or_else(|| cx.shape(s, st.band_label_font, None))
            });
            ThresholdPlace { value: t.value.plotted(), colour, label, label_text: t.label.clone() }
        })
        .collect();

    let off = |h: i32| (i64::from(h) - i64::from(model.origin())) as f32;
    let min_w = st.min_gap_width / px_per_hour.max(f32::MIN_POSITIVE);
    let gaps = gap_spans
        .into_iter()
        .filter(|_| months.is_none())
        .filter_map(|g| {
            let a = off(g.first).max(window.0);
            let z = g.last.map_or(head, |l| off(l).min(head)) + 1.0;
            let z = z.min(window.1.max(head) + 1.0);
            if z <= a {
                return None;
            }
            let z = z.max(a + min_w);
            widget_core::missing::met(&g.reason, None, Some(g.first));
            let known = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.gaps.iter().find(|x| x.key == g.key && x.reason == g.reason)).map(|x| x.words.clone());
            let words = known.unwrap_or_else(|| cx.shape(g.kind.label(), TypeRole::Micro, None));
            let label = ((z - a) * px_per_hour >= words.width + st.gap_label_gap).then(|| words.clone());
            Some(GapPlace { key: g.key, x0: a, x1: z, reason: g.reason, label, words })
        })
        .collect::<Vec<GapPlace>>();
    let (lo, hi) = (model.hour_of(window.0.max(0.0).floor() as u64), model.hour_of(window.1.max(0.0).ceil() as u64).min(model.hour()));
    let none_read = match &months {
        Some(m) => !keys.is_empty() && !m.cols.iter().any(|c| c.read || c.dark.is_some()),
        None => !keys.is_empty() && gaps.is_empty() && !keys.iter().any(|k| model.shows(k, lo, hi)),
    };
    let unread = none_read.then(|| {
        widget_core::missing::met(crate::facts::UNREAD, None, Some(model.hour()));
        prior.as_ref().and_then(|p| p.layout.unread.clone()).unwrap_or_else(|| cx.shape(widget_core::missing::BLANK_VALUE, TypeRole::Micro, None))
    });

    let marker_lane = Rect::new(plot.x0, plot.y1, plot.x1, plot.y1 + lane_h);
    let marker_gaps: Vec<GapPlace> = marker_gap_spans
        .into_iter()
        .filter_map(|g| {
            let a = off(g.first).max(window.0);
            let z = g.last.map_or(head, |l| off(l).min(head)) + 1.0;
            let z = z.min(window.1.max(head) + 1.0);
            if z <= a {
                return None;
            }
            let z = z.max(a + min_w);
            let known = prior.as_ref().filter(|p| p.extends).and_then(|p| p.layout.marker_gaps.iter().find(|x| x.key == g.key && x.reason == g.reason)).map(|x| x.words.clone());
            widget_core::missing::met(&g.reason, None, Some(g.first));
            let words = known.unwrap_or_else(|| cx.shape(widget_core::body::STATE_NOT_RECORDED, TypeRole::Micro, None));
            Some(GapPlace { key: g.key, x0: a, x1: z, reason: g.reason, label: None, words })
        })
        .collect();
    let mt = &model.markers;
    let (title_c, detail_c, art_c, paint_c) = (
        mt.column(col::TITLE).unwrap_or_default(),
        mt.column(col::DETAIL).unwrap_or_default(),
        mt.column(col::ART).unwrap_or_default(),
        mt.column(col::PAINT).unwrap_or_default(),
    );
    let text_opts = widget_core::format::FormatOptions::default();
    let edge_gap = (st.marker_icon_gap - st.marker_icon).max(0.0);
    let drawn_w = |a: &Art| {
        let tag = (widget_core::art::missing(a, cx) && !a.short.is_empty()).then(|| cx.shape(&a.short, cx.styles.missing.tag_font, None).width).filter(|w| *w <= st.marker_icon + cx.styles.missing.gap);
        tag.unwrap_or(0.0).max(st.marker_icon)
    };
    let mut chains: [(f32, Option<usize>); 2] = [(f32::NEG_INFINITY, None); 2];
    let mut label_end = f32::NEG_INFINITY;
    let (lo, hi) = domain.shown_at_rest();
    let y_px = |v: f32| if hi > lo { plot.y1 - (v - lo) / (hi - lo) * plot.height() } else { plot.y1 };
    let on_fill = |fill: Color| widget_core::ctx::readable_on(fill, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark));
    let mut markers: Vec<MarkerPlace> = Vec::new();
    let latest = markers_all.last().map(|m| m.row);
    for m in markers_all {
        {
            let at = off(m.hour);
            if at < window.0 || at > window.1.min(head) {
                continue;
            }
            let Some(row) = mt.row_at(m.row) else { continue };
            let px = plot.x0 + (at - window.0) * px_per_hour;
            let art = row.cells[art_c].art().cloned().filter(|_| !spec.ruled);
            let lane = lane_h >= st.marker_lane && !spec.ruled;
            let tick = if lane_h >= st.marker_lane { st.marker_tick } else { st.marker_tick_small };
            let wide = art.as_ref().filter(|_| lane).map_or(tick, drawn_w);
            let folds = lane_h > 0.0 && !spec.ruled;
            let pictured = art.is_some() && lane;
            let near = |chain: &(f32, Option<usize>)| px - f32::midpoint(wide, 0.0) < chain.0 + edge_gap && chain.1.is_some();
            let chain = if !pictured && near(&chains[1]) { 1 } else { usize::from(pictured) };
            let (last_right, last_icon) = &mut chains[chain];
            if folds && px - f32::midpoint(wide, 0.0) < *last_right + edge_gap
                && let Some(at) = *last_icon
            {
                let into = &mut markers[at];
                into.folded.push(row.key.clone());
                let count = cx.shape(&format!("+{}", into.folded.len()), st.band_label_font, None);
                let centre = plot.x0 + (into.at - window.0) * px_per_hour;
                let mark = if into.icon.is_some() { st.marker_icon } else { tick };
                into.hit.x1 = into.hit.x1.max(centre + f32::midpoint(mark, 0.0) + edge_gap + count.width);
                *last_right = last_right.max(into.hit.x1);
                into.count = Some(count);
                continue;
            }
            let icon = art.filter(|_| lane);
            if folds {
                *last_right = px + f32::midpoint(wide, 0.0);
                *last_icon = Some(markers.len());
            }
            let size = if icon.is_some() { st.marker_icon } else { tick };
            let title_shown = row.cells[title_c].text().map_or(Shown::Missing, |t| Shown::of(widget_core::format::format_text(t, &text_opts).look));
            let detail_shown = row.cells[detail_c].text().map(|t| Shown::of(widget_core::format::format_text(t, &text_opts).look));
            let shown = match (title_shown, detail_shown) {
                (Shown::Missing, _) => Shown::Missing,
                (Shown::Withheld, _) | (_, Some(Shown::Missing | Shown::Withheld)) => Shown::Withheld,
                _ => Shown::Exact,
            };
            let colour = if shown == Shown::Missing {
                cx.ink(st.missing_ink)
            } else {
                row.cells[paint_c].paint().map_or_else(|| cx.ink(st.marker_mark), |p: Paint| softened(p, spec.soft, cx))
            };
            let half = f32::midpoint(size.max(st.marker_icon), 0.0);
            let unshown = icon.as_ref().and_then(|a| widget_core::art::unshown(a, cx));
            if spec.ruled {
                let half = f32::midpoint(st.marker_tick, 0.0);
                let mut title = row.cells[title_c].text().map(|t| widget_core::format::format_text(t, &text_opts).drawn).unwrap_or_default();
                if compact_stack && latest == Some(m.row) && let Some(line) = lines.iter().find(|l| l.spoken.name == title && !l.spoken.printed.is_empty()) {
                    title = format!("{title}  {}", line.spoken.printed);
                }
                let room = (plot.x1 - px - st.rule_label_gap).max(0.0);
                let before = prior.as_ref().filter(|_| !compact_stack).and_then(|p| p.layout.markers.iter().find(|x| x.key == row.key)).and_then(|x| x.label.clone()).filter(|t| t.width <= room);
                let label = (px + st.rule_label_gap >= label_end && !title.is_empty()).then(|| before.unwrap_or_else(|| cx.shape(&title, st.band_label_font, Some(room)))).filter(|t| !t.glyphs.is_empty());
                if let Some(t) = &label {
                    label_end = px + st.rule_label_gap + t.width + st.rule_label_gap;
                }
                let fills = if form == Form::Lines { Vec::new() } else { fills_at(model, form == Form::Share, &lines, m.hour, y_px, cx) };
                let bare = if shown == Shown::Missing { colour } else { cx.ink(st.marker_mark) };
                let rule = rule_inks(&fills, (plot.y0, plot.y1), bare, on_fill);
                let ink = if label.is_some() && shown != Shown::Missing { cx.ink(st.marker_label_ink) } else { colour };
                markers.push(MarkerPlace { key: row.key.clone(), hour: m.hour, at, icon: None, unshown: None, colour, shown, hit: Rect::new(px - half, plot.y0, px + half, plot.y1), ruled: true, label, ink, rule, folded: Vec::new(), count: None });
                continue;
            }
            let half = half.max(f32::midpoint(wide, 0.0));
            let px = px.clamp(plot.x0 + half, (plot.x1 - half).max(plot.x0 + half));
            let at = window.0 + (px - plot.x0) / px_per_hour.max(f32::MIN_POSITIVE);
            let hit = Rect::new(px - half, marker_lane.y0, px + half, marker_lane.y1);
            markers.push(MarkerPlace { key: row.key.clone(), hour: m.hour, at, icon, unshown, colour, shown, hit, ruled: false, label: None, ink: colour, rule: Vec::new(), folded: Vec::new(), count: None });
        }
    }

    let axis_band = Rect::new(plot.x0, axis_top, plot.x1, body.y1);
    let tick_font = cx.ty(st.tick_font);
    let measured = prior.as_mut().map(|p| std::mem::take(&mut p.layout.tick_widths)).unwrap_or_default();
    let sliding = state.zoom.is_none() && matches!(spec.span, Span::Trailing { .. });
    let clearing = (!sliding && in_view && playback_in(model, state, window).is_none()).then(|| widget_core::date_chip::place_after(model.hour(), true, plot.x1, Rect::new(plot.x0, 0.0, body.x1, cx.styles.date_chip.height), prior.as_ref().and_then(|p| p.layout.playhead.as_ref()), cx));
    let resting = clearing.as_ref().map(|chip| {
        let (a, b) = chip.clearance(cx);
        widget_core::date_axis::Chip { span: (a - plot.x0, b - plot.x0), hour: model.hour() }
    });
    let (fresh_ticks, tick_widths) = if months.is_some() || !stacked.dates() { (Vec::new(), measured) } else { time_ticks(model.origin().saturating_add(window.0.floor() as i32), model.origin().saturating_add(window.1.ceil() as i32), plot.width(), (sliding, resting), cx, &measured) };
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
        let rect = legend_rect;
        if !readings.is_empty() {
            let mut x = rect.x0;
            let hits: Vec<_> = legend_keys.into_iter().zip(&readings).map(|(target, reading)| {
                let hit = Rect::from_size(x, rect.y0, reading.width, rect.height());
                x = hit.x1 + side_gap + side_gap;
                (target, hit)
            }).collect();
            legend_kept = prior.as_ref().is_some_and(|p| p.layout.readings == readings && p.layout.legend.as_ref().is_some_and(|(r, e, h)| *r == rect && *e == entries && *h == hits));
            return (rect, entries, hits);
        }
        if let Some(hits) = carried.take() {
            legend_kept = true;
            return (rect, entries, hits);
        }
        match prior.as_mut().filter(|p| p.extends).and_then(|p| p.layout.legend.take()).filter(|(r, e, h)| *r == rect && *e == entries && h.iter().map(|x| &x.0).eq(legend_keys.iter())) {
            Some(kept) => {
                legend_kept = true;
                kept
            }
            None => {
                let hits = legend_keys.iter().cloned().zip(legend_places(&entries, rect, None, placed, cx)).collect();
                (rect, entries, hits)
            }
        }
    });

    let chunk = u64::from(st.history_chunk_count.max(1));
    let last_hour = model.covered().saturating_sub(1);
    let first_bucket = (window.0.min(window_next.0).max(0.0) as u64).min(last_hour) >> shift;
    let last_bucket = ((window.1.max(window_next.1).max(0.0).ceil() as u64).min(last_hour) >> shift).saturating_add(1).min(last_hour >> shift);
    let visible = (first_bucket / chunk, last_bucket / chunk);
    let step = spec.interpolation == Interpolation::Step;
    let fresh = Stamp::fresh;
    let mut stamps = Stamps { chunks: Vec::new(), overlays: fresh(), head: fresh(), dots: fresh(), ticks: fresh(), time: fresh(), tlabels: fresh(), markers: fresh(), legend: fresh(), hover: fresh(), unread: fresh(), playhead: fresh() };
    let playback = playback_in(model, state, window);
    let mark_ring = cx.ink(st.mark_ring);
    if let Some(p) = &prior {
        let b = &p.layout;
        let styled = |x: &LinePlace, y: &LinePlace| x.key == y.key && x.role == y.role && x.lineage == y.lineage && x.colour == y.colour && x.width == y.width && x.opacity == y.opacity && x.area == y.area && x.top == y.top;
        let styles = b.lines.len() == lines.len() && b.lines.iter().zip(&lines).all(|(x, y)| styled(x, y));
        let same_gaps = b.gaps == gaps && b.last_gap_end == last_gap_end && b.origin == model.origin();
        let line_base = p.extends && b.plot == plot && b.form == form && b.scale == scale;
        let merged_alike = |o: &LinePlace, n: &LinePlace| merge_tolerance(&b.domain, b.plot, o.width) == merge_tolerance(&domain, plot, n.width);
        let lit = if b.hold == hold { Vec::new() } else { lit_gaps(model) };
        if line_base && b.lines.len() == lines.len() {
            for (o, n) in b.lines.iter().zip(&mut lines) {
                if !styled(o, n) {
                    continue;
                }
                if n.sparse {
                    if o.sparse && merged_alike(o, n) && b.step == step && b.x_origin == x_origin && same_gaps && o.points == n.points && o.tail == n.tail && (n.tail.is_some() || (p.still && o.head == n.head)) && runs_hold_alike(model, &n.key, &lit, b.hold.0, hold.0) && runs_hold_alike(model, &n.key, &lit, b.hold.1, hold.1) {
                        n.stamp = o.stamp;
                    }
                } else if !o.sparse && n.tail.is_some() && o.tail == n.tail {
                    n.stamp = o.stamp;
                }
            }
        }
        let history = line_base && b.shift == shift && b.chunk == chunk && b.grain == grain && b.step == step && b.stack_key == stack_key && styles && b.lines.iter().zip(&lines).all(|(o, n)| merged_alike(o, n));
        let chunked_quiet = form == Form::Lines && same_gaps && b.lines.len() == lines.len() && b.lines.iter().zip(&lines).all(|(o, n)| n.sparse || (!o.sparse && o.points == n.points && o.tail == n.tail && n.tail.is_some()));
        let cap = |l: &LinePlace| l.tail.map(|t| t.bucket);
        let capped_alike = |c: u64| {
            let hi = (c + 1) * chunk - 1;
            b.lines.iter().zip(&lines).all(|(o, n)| o.sparse == n.sparse && (cap(o) == cap(n) || (cap(o).is_none_or(|v| v > hi) && cap(n).is_none_or(|v| v > hi))))
        };
        let held_alike = |c: u64| {
            let (a, z) = ((c * chunk).saturating_sub(1) << shift, ((c + 1) * chunk) << shift);
            let within = |h: (u64, u64)| (h.0.clamp(a, z), h.1.clamp(a, z));
            within(b.hold) == within(hold)
        };
        for c in visible.0..=visible.1 {
            let sealed = ((c + 1) * chunk) << shift < model.covered();
            let kept = b.stamps.chunks.iter().find(|x| x.0 == c).filter(|x| history && (x.1 || p.still || chunked_quiet) && capped_alike(c) && held_alike(c)).map(|x| x.2);
            stamps.chunks.push((c, sealed, kept.unwrap_or_else(fresh), 0));
        }
        if b.bands == bands && b.thresholds == thresholds && b.plot == plot {
            stamps.overlays = b.stamps.overlays;
        }
        let all_tailed = b.lines.iter().all(|l| l.tail.is_some() || l.head.is_none()) && lines.iter().all(|l| l.tail.is_some() || l.head.is_none());
        let same_leads = b.lines.len() == lines.len() && b.lines.iter().zip(&lines).all(|(x, y)| x.head.filter(|_| x.tail.is_none()) == y.head.filter(|_| y.tail.is_none()));
        if (all_tailed && line_base) || (history && p.heads && b.visible.1 == visible.1 && same_leads) {
            stamps.head = b.stamps.head;
        }
        let same_dots = line_base && b.mark_ring == mark_ring && b.lines.len() == lines.len() && b.lines.iter().zip(&lines).all(|(x, y)| x.key == y.key && x.colour == y.colour && x.head.is_some() == y.head.is_some());
        if same_dots {
            stamps.dots = b.stamps.dots;
        }
        if ticks_kept && b.plot == plot && b.scale == scale && (b.axis.lo < 0.0) == (axis.lo < 0.0) {
            stamps.ticks = b.stamps.ticks;
        }
        if b.gaps == gaps && b.x_origin == x_origin && b.plot == plot && b.origin == model.origin() {
            stamps.time = b.stamps.time;
        }
        if same_ticks && b.axis_band == axis_band && b.origin == model.origin() && b.x_origin == x_origin && b.plot == plot {
            stamps.tlabels = b.stamps.tlabels;
        }
        let drawn = |m: &MarkerPlace| (m.key.clone(), m.at, m.icon.clone(), m.colour, m.shown, m.hit.width(), m.hit.y0, m.hit.y1, m.label.as_ref().map(|t| t.width.to_bits()), m.ink, (m.rule.clone(), m.folded.clone(), m.hit.x0.to_bits()));
        if b.markers.len() == markers.len() && b.markers.iter().map(drawn).eq(markers.iter().map(drawn)) && b.marker_gaps == marker_gaps && b.x_origin == x_origin && b.px_per_hour == px_per_hour {
            stamps.markers = b.stamps.markers;
        }
        if legend_kept {
            stamps.legend = b.stamps.legend;
        }
        if b.unread == unread && b.plot == plot {
            stamps.unread = b.stamps.unread;
        }
    } else {
        for c in visible.0..=visible.1 {
            stamps.chunks.push((c, ((c + 1) * chunk) << shift < model.covered(), fresh(), 0));
        }
    }
    let mut layout = ChartLayout {
        body,
        headline,
        plot,
        small,
        form,
        stacked,
        under: None,
        origin: model.origin(),
        hour: model.hour(),
        covered: model.covered(),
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
        hold,
        scale,
        axis,
        y_ticks,
        y_label_right: plot.x0 - st.plot_gap,
        time_ticks,
        tick_widths,
        axis_band,
        playhead: None,
        hidden_ticks: Vec::new(),
        legend,
        readings,
        placed,
        legend_hidden,
        lines,
        stack_key,
        mark_ring,
        last_gap_end,
        labels,
        label_order,
        label_more,
        label_x,
        label_lane,
        gaps,
        markers,
        marker_gaps,
        marker_lane,
        bands,
        thresholds,
        unread,
        hover: None,
        pointer: state.pointer_x.filter(|_| state.hover.is_some()),
        months,
        playback,
        tip_rows: usize::try_from(cx.styles.chrome.tooltip_rows_count).unwrap_or(usize::MAX),
        tip_list: usize::try_from(cx.styles.chrome.tooltip_list_count).unwrap_or(usize::MAX),
        paints,
        panels: None,
        value_slot,
        figure_widths,
        readout: (plot.height() < st.readout_plot_min && spec.months.is_none() && !state.legend_open).then(|| readout_of(model, full, cx)).flatten().map(|r| match prior.as_ref().and_then(|p| p.layout.readout.as_ref()).filter(|was| **was == r) {
            Some(was) => Readout { stamp: was.stamp, ..r },
            None => r,
        }),
        stamps,
        max_aspect: cx.styles.time_chart.max_aspect,
    };
    if layout.months.is_some() {
        layout.stamps.chunks.clear();
    }
    let seams_hold = prior.as_ref().filter(|p| p.extends && p.layout.shift == shift && p.layout.chunk == chunk && p.layout.form == form && p.layout.step == step && p.layout.stack_key == layout.stack_key);
    let seams: Vec<u64> = layout
        .stamps
        .chunks
        .iter()
        .map(|x| {
            let held = seams_hold.filter(|p| ((x.0 + 1) * chunk + 1) << shift <= p.layout.covered).and_then(|p| p.layout.stamps.chunks.iter().find(|y| y.0 == x.0)).map(|y| y.3);
            held.unwrap_or_else(|| crate::marks::seam(model, &layout, x.0))
        })
        .collect();
    for (x, seam) in layout.stamps.chunks.iter_mut().zip(seams) {
        x.3 = seam;
        let before = prior.as_ref().and_then(|p| p.layout.stamps.chunks.iter().find(|y| y.0 == x.0));
        if before.is_some_and(|y| y.2 == x.2 && y.3 != seam) {
            x.2 = Stamp::fresh();
        }
    }
    let prior_chip = |p: &Prior<'_>| p.layout.playhead.clone();
    let (shown_hour, shown_x) = layout.playback.map_or((model.hour(), plot.x1), |(hour, at)| (hour, layout.to_px(at)));
    let resting_chip = |hour: i32, x: f32, l: &ChartLayout, prior: Option<&DateChip>| widget_core::date_chip::place_after(hour, true, x, Rect::new(l.plot.x0, l.axis_band.y0, l.body.x1, l.axis_band.y1), prior, cx);
    layout.playhead = (in_view && layout.months.is_none()).then(|| {
        let prior = clearing.or_else(|| prior.as_ref().and_then(prior_chip));
        if layout.playback.is_none() { resting_chip(shown_hour, shown_x, &layout, prior.as_ref()) } else { date_chip(shown_hour, shown_x, &layout, prior.as_ref(), cx) }
    });
    layout.hover = hover(model, &layout, state, prior.as_ref().and_then(|p| p.layout.hover.as_ref()).and_then(|h| h.chip.as_ref()), cx);
    layout.hidden_ticks = hidden_ticks(&layout, cx);
    if let Some(p) = &prior {
        if p.layout.hover == layout.hover && p.layout.plot == layout.plot {
            layout.stamps.hover = p.layout.stamps.hover;
        }
        let rule_x = |l: &ChartLayout| l.playback.map(|(_, at)| l.to_px(at).round());
        if p.layout.playhead_chip(cx) == layout.playhead_chip(cx) && p.layout.plot == layout.plot && rule_x(&p.layout) == rule_x(&layout) {
            layout.stamps.playhead = p.layout.stamps.playhead;
        }
        if p.layout.hidden_ticks != layout.hidden_ticks {
            layout.stamps.tlabels = Stamp::fresh();
        }
    }
    layout
}

fn hover(model: &TimeChartModel, l: &ChartLayout, state: &ChartState, prior: Option<&DateChip>, cx: &Ctx<'_>) -> Option<HoverPlace> {
    let hour = state.shown_hour()?;
    if let Some(m) = &l.months {
        let s = m.slot_of(hour)?;
        let hour = m.hour_of(s);
        return Some(HoverPlace { hour, at: model.offset(hour)? as f32, px: f32::midpoint(s.x0, s.x1), nearest: state.line.clone(), on: state.line.clone(), dots: Vec::new(), chip: None, exact: None, held: None });
    }
    let exact = Exactly::at(state.exact.as_ref(), hour).cloned();
    let at = model.offset(hour)? as f32;
    if at < l.window.0 || at > l.window.1 || hour > model.hour() {
        return None;
    }
    let mut dots = Vec::new();
    for line in &l.lines {
        if l.form != Form::Lines && line.role != Role::Ceiling {
            continue;
        }
        let Some(said) = said_hovered(model, exact.as_ref(), &line.key, hour) else { continue };
        let Some(m) = said.measured else { continue };
        dots.push(Dot { key: line.key.clone(), value: l.scale.y(m.plotted()), colour: line.colour, shown: said.shown() });
    }
    let closest = |reach: f32| {
        let y = state.pointer_y?;
        dots.iter().map(|d| (d, (l.y_px(d.value) - y).abs())).filter(|(_, off)| *off <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(d, _)| d.key.clone())
    };
    let nearest = state.line.clone().or_else(|| closest(f32::INFINITY));
    let on = state.line.clone().or_else(|| closest(f32::midpoint(cx.styles.frame.hit_target, 0.0)));
    let parted = l.form == Form::Lines && model.has_parts();
    dots.retain(|d| l.form != Form::Lines || (parted && Some(&d.key) == nearest.as_ref()));
    let px = l.to_px(at);
    let years: Vec<(f32, f32)> = l.time_ticks.iter().filter(|(t, _)| widget_core::date_axis::hidden_by(hour, t)).filter_map(|(t, text)| {
        let x = l.to_px((i64::from(t.hour) - i64::from(l.origin)) as f32);
        Some((x, x + text.as_ref()?.width))
    }).collect();
    let with_end: Vec<(f32, f32)> = years.iter().copied().chain(l.playhead.as_ref().map(|c| (c.rect.x0, c.rect.x1))).collect();
    let room = Rect::new(l.plot.x0, l.axis_band.y0, l.body.x1, l.axis_band.y1);
    let chip = widget_core::date_chip::place_clear(hour, true, px, room, prior, &with_end, cx).or_else(|| widget_core::date_chip::place_clear(hour, true, px, room, prior, &years, cx));
    let held = HoverPlace::held(model, state, hour);
    Some(HoverPlace { hour, at, px, nearest, on, dots, chip, exact, held })
}

fn apart(ticks: &[Decimal], at: impl Fn(f32) -> f32, (lo, hi): (f64, f64), height: f32, line: f32) -> Vec<Decimal> {
    let span = (hi - lo) as f32;
    if span <= 0.0 {
        return ticks.to_vec();
    }
    let y = |d: &Decimal| (at(d.to_f64() as f32) - lo as f32) / span * height;
    let mut kept: Vec<Decimal> = Vec::with_capacity(ticks.len());
    for d in ticks {
        if kept.last().is_none_or(|last| (y(d) - y(last)).abs() >= line) {
            kept.push(*d);
        }
    }
    kept
}
