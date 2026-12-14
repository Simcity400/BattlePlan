use std::collections::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Point, Rect, ShapedText, Stamp, Tween};
use scene_style::TypeRole;
use widget_core::art::unshown;
use widget_core::date::quarter_of;
use widget_core::date_chip::DateChip;
use widget_core::legend_at::{self, LegendAt};
use widget_core::model::{Cell, RowKey};
use widget_core::series::Dealt;
use widget_core::stamp::row_stamp;
use widget_core::{Art, Ctx, Fact, ListState, Previous, Rows, Shown, TextValue};

use crate::lanes::facts::{self, Census, Index, Said, TileFacts};
use crate::lanes::family::HeatLanes;
use crate::lanes::model::{LanesModel, Run, col};
use crate::legend::{self, Entry, Legend, Sample};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LaneTarget {
    Lane(RowKey),
    Readout(RowKey),
    Run(RowKey, i32),
    Hole(RowKey, i32),
    Remove(RowKey),
    Legend(Arc<str>),
}

impl LaneTarget {
    pub fn lane(&self) -> Option<&RowKey> {
        match self {
            LaneTarget::Lane(k) | LaneTarget::Readout(k) | LaneTarget::Run(k, _) | LaneTarget::Hole(k, _) | LaneTarget::Remove(k) => Some(k),
            LaneTarget::Legend(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub key: RowKey,
    pub from: Point,
    pub at: Point,
    pub grab: f32,
    pub moved: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanesState {
    pub list: ListState<LaneTarget>,
    pub at: Option<Point>,
    pub drag: Option<Drag>,
    pub order: Option<Vec<RowKey>>,
    pub legend_open: bool,
}

impl LanesState {
    fn draws_as(&self, other: &Self) -> bool {
        self.list.draws_as(&other.list) && self.at == other.at && self.drag == other.drag && self.order == other.order && self.legend_open == other.legend_open
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Size {
    Tiny,
    Compressed,
    Medium,
    Wide,
}

impl Size {
    pub fn of(body: Rect, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.heat_lanes;
        let width = body.width() + cx.styles.frame.body_pad_x + cx.styles.frame.body_pad_x;
        if width >= st.wide_min {
            Size::Wide
        } else if width >= st.medium_min {
            Size::Medium
        } else if width >= st.compressed_min {
            Size::Compressed
        } else {
            Size::Tiny
        }
    }

    pub fn stacked(self) -> bool {
        self <= Size::Compressed
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TileLook {
    Ramp { t: f32 },
    Hatch,
    Missing,
    Fill(Color),
    Track,
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedTile {
    pub target: LaneTarget,
    pub part: usize,
    pub rect: Tween<Rect>,
    pub look: TileLook,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedReadout {
    pub rect: Rect,
    pub text: Option<(f32, ShapedText, Color)>,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedLane {
    pub index: usize,
    pub key: RowKey,
    pub top: f32,
    pub height: f32,
    pub section: Option<ShapedText>,
    pub art: Option<(Rect, Art)>,
    pub art_unshown: Option<Arc<str>>,
    pub name: Option<(f32, f32, ShapedText, Color)>,
    pub name_shown: Shown,
    pub name_band: Rect,
    pub cue: Option<(f32, ShapedText, Color)>,
    pub remove: Rect,
    pub track: Rect,
    pub done: Vec<PlacedTile>,
    pub live: Vec<PlacedTile>,
    pub readout: Option<PlacedReadout>,
    pub spoken: (String, String, String),
    pub signature: (usize, Option<RowKey>, usize, Option<Run>),
    pub done_stamp: Stamp,
    pub live_stamp: Stamp,
    pub done_reach: f32,
    pub lifted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Geo {
    pub body: Rect,
    pub legend: Option<(Rect, LegendAt)>,
    pub rows_top: f32,
    pub viewport: f32,
    pub axis: Rect,
    pub name_x1: f32,
    pub plot: Rect,
    pub value: Option<(f32, f32)>,
    pub label_h: f32,
    pub row_h: f32,
    pub section_h: f32,
    pub lanes_extent: f32,
    pub extent: f32,
    pub start: i32,
    pub end: i32,
    pub flags: bool,
    pub names: widget_core::ctx::FlagSet,
    pub stacked: bool,
    pub tiny: bool,
    pub short_years: bool,
    pub now_band: Option<Rect>,
    pub natural: widget_core::natural::Natural,
}

impl Geo {
    pub fn x(&self, hour: i32) -> f32 {
        let span = f64::from(self.end) + 1.0 - f64::from(self.start);
        let f = if span > 0.0 { (f64::from(hour) - f64::from(self.start)) / span } else { 0.0 };
        (f64::from(self.plot.x0) + f.clamp(0.0, 1.0) * f64::from(self.plot.width())) as f32
    }

    pub fn hour_at(&self, x: f32) -> i32 {
        let w = f64::from(self.plot.width());
        let span = f64::from(self.end) + 1.0 - f64::from(self.start);
        if w <= 0.0 {
            return self.start;
        }
        let f = (f64::from(x - self.plot.x0) / w).clamp(0.0, 1.0);
        (f64::from(self.start) + f * span).floor().min(f64::from(self.end)) as i32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub x: f32,
    pub text: ShapedText,
}

#[derive(Clone, Debug)]
pub struct DrillMotion {
    pub entering: Vec<RowKey>,
    pub arrived: Vec<RowKey>,
    pub grow: Option<Rect>,
    pub shift: f32,
    pub clip: Rect,
    pub detail_stamp: Stamp,
}

impl DrillMotion {
    fn at_rest(shift: f32, clip: Rect, detail_stamp: Stamp) -> Self {
        Self { entering: Vec::new(), arrived: Vec::new(), grow: None, shift, clip, detail_stamp }
    }
}

fn lane_keys(m: &LanesModel) -> Vec<&RowKey> {
    m.lanes.rows().iter().map(|r| &r.key).collect()
}

#[derive(Clone, Debug)]
pub struct LanesLayout {
    pub geo: Geo,
    pub scroll: f32,
    pub whole: f32,
    pub tops: Vec<(f32, f32)>,
    pub order: Vec<usize>,
    pub window: (usize, usize),
    pub index: Index,
    pub census: Census,
    pub legend: Legend,
    pub legend_marks: legend::Placed,
    pub ticks: Vec<Tick>,
    pub grid: Vec<f32>,
    pub playhead_chip: Option<DateChip>,
    pub now: Option<Tick>,
    pub hover: Option<(i32, f32)>,
    pub hover_chip: Option<DateChip>,
    pub gap_bridges: Vec<Rect>,
    pub visible: Vec<PlacedLane>,
    pub scores: Index,
    pub detail: Option<crate::lanes::scores::Detail>,
    pub drill: DrillMotion,
    pub playhead: Tween<f32>,
    pub chrome: Stamp,
    pub overlay: Stamp,
    pub tip_lanes: usize,
}

impl LanesLayout {
    pub fn rows<'a>(&'a self, model: &'a LanesModel) -> LaneRows<'a> {
        LaneRows { model, layout: self }
    }

    pub fn placed(&self, key: &RowKey) -> Option<&PlacedLane> {
        self.visible.iter().find(|p| &p.key == key)
    }

    pub fn lane_rect(&self, model: &LanesModel, key: &RowKey) -> Option<Rect> {
        let i = model.lanes.position(key)?;
        let (top, h) = self.tops.get(i).copied()?;
        let y = self.geo.rows_top + top - self.scroll;
        Some(Rect::new(self.geo.body.x0, y, self.geo.body.x1, y + h))
    }

    pub fn shown_keys<'a>(&'a self, model: &'a LanesModel) -> impl Iterator<Item = &'a RowKey> + 'a {
        self.order.iter().filter(|&&i| !facts::is_section(model, i)).map(|&i| &model.lanes.rows()[i].key)
    }
}

pub struct LaneRows<'a> {
    model: &'a LanesModel,
    layout: &'a LanesLayout,
}

impl Rows<LaneTarget> for LaneRows<'_> {
    fn len(&self) -> usize {
        self.model.lanes.len()
    }

    fn target(&self, index: usize) -> LaneTarget {
        LaneTarget::Lane(self.model.lanes.rows()[index].key.clone())
    }

    fn position(&self, target: &LaneTarget) -> Option<usize> {
        if matches!(target, LaneTarget::Legend(_)) {
            return Some(self.layout.order.last().copied().unwrap_or_default());
        }
        let i = self.model.lanes.position(target.lane()?)?;
        if facts::is_section(self.model, i) {
            return None;
        }
        let ix = &self.layout.index;
        let valid = match target {
            LaneTarget::Lane(_) | LaneTarget::Remove(_) => true,
            LaneTarget::Readout(_) => self.layout.geo.value.is_some(),
            LaneTarget::Run(lane, s) => ix.starting(self.model, lane, *s).is_some(),
            LaneTarget::Hole(lane, s) => facts::hole_starts(self.model, ix, lane, *s),
            LaneTarget::Legend(_) => true,
        };
        valid.then_some(i)
    }

    fn is_heading(&self, index: usize) -> bool {
        facts::is_section(self.model, index)
    }

    fn span(&self, index: usize) -> (f32, f32) {
        self.layout.tops.get(index).copied().unwrap_or_default()
    }

    fn name(&self, index: usize) -> &str {
        let at = self.model.lanes.column(col::NAME);
        at.and_then(|c| self.model.lanes.get(index, c)).and_then(Cell::text).and_then(TextValue::text).map_or("", |t| t.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.geo.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.geo.extent
    }

    fn band(&self, y: f32) -> (f32, f32) {
        let l = self.layout;
        lane_band(&l.order, &l.tops, l.geo.extent, y)
    }
}

fn lane_band(order: &[usize], tops: &[(f32, f32)], extent: f32, y: f32) -> (f32, f32) {
    widget_core::list::band_of(order.len(), |k| tops[order[k]].0, extent, y)
}

fn fits(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn category_sample(c: &crate::scale::Category, series: &Dealt<Arc<str>>, cx: &Ctx<'_>) -> Sample {
    crate::legend::category_colour(c, series, cx).map_or_else(|| Sample::Outline(cx.ink(cx.styles.heat_lanes.track_ground)), Sample::Fill)
}

fn legend_of(model: &LanesModel, census: &Census, series: &Dealt<Arc<str>>, cx: &Ctx<'_>) -> Legend {
    let spec = &model.spec.0;
    let entries: Vec<Entry> = spec
        .categories
        .iter()
        .map(|c| Entry { label: c.label.to_string(), look: category_sample(c, series, cx), id: Some(c.key.clone()), hidden: widget_core::legend_toggle::is_hidden(&spec.hidden, &c.key) })
        .collect();
    let ends = spec.ends.as_ref().map(|(a, b)| (&**a, &**b));
    let ramp = census.levels.then(|| legend::ramp_key(&census.span, &spec.scale.format, ends));
    let unit = spec.scale.unit.as_deref().filter(|_| ends.is_none()).map(str::to_owned);
    Legend { states: legend::states(&census.seen, census.idle), ramp, unit, entries, states_last: true, open: false }
}

pub struct Said2 {
    pub text: String,
    pub spoken: String,
    pub shown: Shown,
    pub quiet: bool,
}

fn said_at(m: &LanesModel, runs: &[&Run], census: &Census, cx: &Ctx<'_>) -> Said2 {
    let _ = (census, cx);
    match facts::at_hour(m, runs, m.hour) {
        Some(run) => {
            let t = facts::tile(m, &run.tile);
            if t.hidden(&m.spec.0.hidden) {
                return Said2 { text: widget_core::legend_toggle::HIDDEN.to_owned(), spoken: widget_core::legend_toggle::HIDDEN.to_owned(), shown: Shown::Exact, quiet: true };
            }
            if matches!(&t.said, Said::Figure(f) if facts::idle(f.value())) {
                return Said2 { text: facts::IDLE.to_owned(), spoken: facts::IDLE.to_owned(), shown: Shown::Exact, quiet: true };
            }
            let (text, shown) = t.printed(&m.spec.0.hidden);
            Said2 { text, spoken: t.spoken(), shown, quiet: shown == Shown::Missing }
        }
        None if let Some(g) = facts::gap_at(m, m.hour) => Said2 { text: g.kind.label().to_owned(), spoken: facts::gap_said(g, g.kind.label().to_owned()), shown: Shown::Missing, quiet: true },
        None => Said2 { text: facts::IDLE.to_owned(), spoken: facts::IDLE.to_owned(), shown: Shown::Exact, quiet: true },
    }
}

fn display_order(model: &LanesModel, state: &LanesState) -> Vec<usize> {
    let n = model.lanes.len();
    let mut order: Vec<usize> = (0..n).collect();
    if let Some(keys) = &state.order {
        let placed: Vec<usize> = keys.iter().filter_map(|k| model.lanes.position(k)).collect();
        if placed.len() == n {
            order = placed;
        }
    }
    order
}

fn dragged(order: &mut Vec<usize>, model: &LanesModel, state: &LanesState, pitch: f32, rows_top: f32, scroll: f32) -> Option<usize> {
    let drag = state.drag.as_ref().filter(|d| d.moved)?;
    let i = model.lanes.position(&drag.key)?;
    let from = order.iter().position(|&j| j == i)?;
    order.remove(from);
    let top = drag.at.y - drag.grab - rows_top + scroll;
    let to = ((top / pitch.max(1.0)).round().max(0.0) as usize).min(order.len());
    let _ = from;
    order.insert(to, i);
    Some(i)
}

struct Frame<'a> {
    model: &'a LanesModel,
    next: Option<&'a LanesModel>,
    next_index: Option<Index>,
    geo: &'a Geo,
    census: &'a Census,
    series: &'a Dealt<Arc<str>>,
}

fn wanted_name(model: &LanesModel, flags: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.heat_lanes;
    let style = cx.ty(TypeRole::Body);
    let lanes: Vec<usize> = (0..model.lanes.len()).filter(|&i| !facts::is_section(model, i)).collect();
    let widest = widget_core::fit::sample_widest_with(&lanes, cx.styles.frame.label_sample_count as usize, |&i| facts::lane_name(model, i).drawn.len(), |&i| cx.text.width(&facts::lane_name(model, i).drawn, &style));
    let flag = if flags { st.flag_w + st.flag_gap } else { 0.0 };
    flag + widest + st.flag_gap + st.remove_size + st.pad
}

fn geometry(model: &LanesModel, body: Rect, legend: &Legend, readouts: &[Said2], drilled: bool, cx: &Ctx<'_>) -> Geo {
    let st = &cx.styles.heat_lanes;
    let spec = &model.spec.0;
    let size = Size::of(body, cx);
    let wide = size == Size::Wide;
    let max_lines = widget_core::paint::legend_lines(LegendAt::Top, body.height(), cx);
    let at = spec.legend.shown(wide);
    let stacked = size.stacked();
    let tiny = size == Size::Tiny;
    let value_font = cx.ty(TypeRole::Data);
    let now_w = if stacked { 0.0 } else { cx.text.width(facts::NOW, &cx.ty(TypeRole::Label)) };
    let value_w = if tiny { 0.0 } else { readouts.iter().map(|r| cx.text.width(&r.text, &value_font)).fold(now_w, f32::max).ceil() };
    let head_w = if stacked || tiny || at != LegendAt::Top { 0.0 } else { value_w + st.pad };
    let lines = if legend.is_empty() { 0 } else { legend::lines(legend, fits(body.width() - head_w), max_lines, st.legend_step_width, cx) };
    let band = cx.styles.legend.row_height * lines as f32;
    let (legend_rect, plot_area) = if legend.is_empty() {
        (None, body)
    } else {
        let split = legend_at::split(body, at, wide, band, cx.styles.legend.side_width, st.plot_top_pad);
        let shrunk = if split.at == LegendAt::Top { Rect::new(split.legend.x0, split.legend.y0, (split.legend.x1 - head_w).max(split.legend.x0), split.legend.y1) } else { split.legend };
        (Some((shrunk, split.at)), split.plot)
    };
    let now_band = legend_rect.filter(|(_, a)| *a == LegendAt::Top && head_w > 0.0).map(|(r, _)| Rect::new(body.x1 - value_w, r.y0, body.x1, r.y0 + cx.styles.legend.row_height));
    let rows_top = plot_area.y0 + if legend_rect.is_some_and(|(_, a)| a == LegendAt::Top) { 0.0 } else { st.plot_top_pad };
    let axis_y0 = (plot_area.y1 - st.axis_height).max(rows_top);
    let flags = model.lanes.column(col::ART).is_some_and(|a| model.lanes.rows().iter().any(|r| r.cells[a].art().is_some()));
    let name_w = if stacked {
        0.0
    } else {
        let room = plot_area.width() - value_w - st.pad - st.pad;
        let lane_flag = |i: usize| facts::lane_art(model, i).is_some_and(widget_core::Art::is_flag);
        let mut named = (0..model.lanes.len()).filter(|&i| !facts::is_section(model, i)).peekable();
        let all_flagged = flags && named.peek().is_some() && named.all(lane_flag);
        let drills = model.spec.0.drill.as_ref().is_some_and(|d| !d.parts.is_empty());
        let wanted = wanted_name(model, flags, cx) + if drills { widget_core::paint::drill_cue_width(cx) } else { 0.0 };
        let shown = !all_flagged || (cx.names && wanted.ceil() <= room - cx.styles.frame.named_time_plot_least);
        let flags_alone = st.flag_w + st.flag_gap + st.remove_size + st.pad;
        widget_core::fit::label_beside(room, if shown { wanted } else { flags_alone }, cx.styles.frame.time_plot_least)
    };
    let (name_x1, plot_x0, plot_x1, value) = if stacked {
        let value = (!tiny).then_some((plot_area.x1 - value_w, plot_area.x1));
        (plot_area.x1, plot_area.x0, plot_area.x1, value)
    } else {
        let name_x1 = (plot_area.x0 + name_w).min(plot_area.x1);
        let value_x0 = (plot_area.x1 - value_w).max(name_x1);
        let plot_x1 = (value_x0 - st.pad).max(name_x1 + st.pad);
        (name_x1, (name_x1 + st.pad).min(plot_x1), plot_x1, Some((value_x0, plot_area.x1)))
    };
    let label_h = if stacked { st.label_height } else { 0.0 };
    let viewport = fits(axis_y0 - rows_top);
    let lanes = (0..model.lanes.len()).filter(|&i| !facts::is_section(model, i)).count();
    let sections = model.lanes.len() - lanes;
    let track_row = if stacked { st.row_min } else { st.row_height };
    let full = widget_core::list::whole(label_h + track_row);
    let section = widget_core::list::whole(st.section_height);
    let spans: Vec<(f32, f32)> = (0..model.lanes.len())
        .scan(0.0, |y, i| {
            let (h, gap) = if facts::is_section(model, i) { (section, 0.0) } else { (full, widget_core::list::whole(st.row_gap)) };
            let span = (*y, h);
            *y += h + gap;
            Some(span)
        })
        .collect();
    let extent = |row: f32, section: f32| fits(lanes as f32 * (row + widget_core::list::whole(st.row_gap)) + sections as f32 * section - widget_core::list::whole(st.row_gap));
    let trim = widget_core::list::spans(&spans, extent(full, section), viewport).tighten(0.0, cx.styles.frame.row_tighten);
    let (row_h, section_h) = (full - trim, section - trim);
    let lanes_extent = extent(row_h, section_h);
    let whole = lanes_extent;
    let natural = match drilled {
        true => widget_core::natural::Natural::FILLS,
        false => widget_core::natural::Natural::tall(rows_top - body.y0 + fits(lanes as f32 * (label_h + track_row + st.row_gap) + sections as f32 * st.section_height - st.row_gap) + st.axis_height + body.y1 - plot_area.y1),
    };
    let (axis_y0, viewport) = if whole < viewport && !drilled { ((rows_top + whole).ceil(), whole) } else { (axis_y0, viewport) };
    let axis_y1 = (axis_y0 + st.axis_height).min(plot_area.y1);
    let value_room = match (stacked, value) {
        (true, Some((x0, _))) => x0 - st.pad,
        _ => name_x1 - st.pad,
    };
    let flagged: Vec<String> = (0..model.lanes.len())
        .filter(|&i| !facts::is_section(model, i) && facts::lane_art(model, i).is_some_and(widget_core::Art::is_flag))
        .map(|i| facts::lane_name(model, i).drawn)
        .collect();
    let name_room = fits(value_room - body.x0 - st.flag_w - st.flag_gap - st.remove_size);
    let names = cx.flag_set(flagged.iter().map(|n| (n.as_str(), name_room)), TypeRole::Body);
    Geo {
        body,
        legend: legend_rect,
        rows_top,
        viewport,
        axis: Rect::new(plot_x0, axis_y0, plot_x1, axis_y1),
        name_x1,
        plot: Rect::new(plot_x0, rows_top, plot_x1, axis_y0),
        value,
        label_h,
        row_h,
        section_h,
        lanes_extent,
        extent: whole,
        start: spec.start,
        end: spec.end,
        flags,
        names,
        stacked,
        tiny,
        short_years: stacked,
        now_band,
        natural,
    }
}

fn day_of(hour: i32) -> i32 {
    widget_core::date::game_date(hour).map_or(hour, |d| hour - i32::from(d.hour) + 1)
}

fn axis_start(model: &LanesModel, census: &Census) -> i32 {
    let spec = &model.spec.0;
    census.first.and_then(quarter_of).filter(|q| *q > spec.start && *q <= model.hour).unwrap_or(spec.start)
}

fn tops_of(model: &LanesModel, order: &[usize], geo: &Geo, cx: &Ctx<'_>) -> Vec<(f32, f32)> {
    let st = &cx.styles.heat_lanes;
    let mut tops = vec![(0.0, 0.0); model.lanes.len()];
    let mut y = 0.0;
    for &i in order {
        let section = facts::is_section(model, i);
        let h = if section { geo.section_h } else { geo.row_h };
        tops[i] = (y, h);
        y += h + if section { 0.0 } else { widget_core::list::whole(st.row_gap) };
    }
    tops
}

fn date_chip(hour: i32, x: f32, geo: &Geo, prior: Option<&DateChip>, cx: &Ctx<'_>) -> Option<DateChip> {
    (geo.plot.width() > 0.0 && geo.axis.height() >= cx.styles.date_chip.height).then(|| widget_core::date_chip::place(hour, true, x, geo.axis, prior, cx))
}

fn ticks(geo: &Geo, chips: &[&DateChip], cx: &Ctx<'_>) -> (Vec<Tick>, Vec<f32>) {
    let font = cx.ty(TypeRole::Label);
    let measure = |s: &str| cx.text.width(s, &font);
    let clear: Vec<(f32, f32)> = chips.iter().map(|c| c.clearance(cx)).map(|(a, b)| (a - geo.plot.x0, b - geo.plot.x0)).collect();
    let axis = widget_core::date_axis::Axis { from: geo.start, to: geo.end, width: geo.plot.width(), finest: widget_core::date_axis::Unit::Day, short: geo.short_years, clear: &clear, chip: None };
    let mut out: Vec<Tick> = Vec::new();
    let mut grid = Vec::new();
    for t in widget_core::date_axis::ticks(axis, &measure, &cx.styles.date_axis) {
        let x = geo.x(t.hour).round();
        if x > geo.plot.x0 && x < geo.plot.x1 {
            grid.push(x);
        }
        if let Some(label) = t.label {
            out.push(Tick { x, text: cx.shape(&label, TypeRole::Label, None) });
        }
    }
    (out, grid)
}

fn ramp_look(f: &Fact<'_>, census: &Census) -> (TileLook, Shown) {
    if facts::idle(f.value()) {
        return (TileLook::Track, Shown::Exact);
    }
    let shown = Shown::of(f.text().look);
    match (shown, f.value().measured().and_then(|v| census.span.position(v))) {
        (Shown::Exact, Some(t)) => (TileLook::Ramp { t }, shown),
        (Shown::Withheld, _) => (TileLook::Nothing, Shown::Withheld),
        _ => (TileLook::Missing, Shown::Missing),
    }
}

fn look_of(t: &TileFacts<'_>, hidden: &[Arc<str>], census: &Census, series: &Dealt<Arc<str>>, cx: &Ctx<'_>) -> (TileLook, Shown) {
    if t.hidden(hidden) {
        return (TileLook::Track, Shown::Exact);
    }
    match &t.said {
        Said::Figure(f) => ramp_look(f, census),
        Said::Category(c, _) => {
            let look = match c {
                Some(c) => crate::legend::category_colour(c, series, cx).map_or(TileLook::Track, TileLook::Fill),
                None => TileLook::Track,
            };
            (look, Shown::Exact)
        }
        Said::Parts(..) => match t.lead(hidden) {
            Some((facts::Part { category: Some(c), .. }, lead)) if t.whole() => {
                let colour = crate::legend::category_colour(c, series, cx).unwrap_or_else(|| cx.ink(cx.styles.heat_lanes.track_ground));
                let st = &cx.styles.heat_lanes;
                (TileLook::Fill(colour.with_alpha(st.lead_floor_opacity + (1.0 - st.lead_floor_opacity) * lead)), Shown::Exact)
            }
            _ => (TileLook::Missing, Shown::Missing),
        },
    }
}

fn tile_rect(geo: &Geo, track: Rect, (first, last): (i32, i32), edge: Option<i32>, playhead: f32, cx: &Ctx<'_>) -> (Rect, f32) {
    let x0 = geo.x(first);
    let want = geo.x(last + 1).max(x0 + cx.hairline());
    let reach = edge.map_or(want, |e| want.min(geo.x(e)));
    let x1 = reach.min(playhead);
    (Rect::new(x0.min(x1 - cx.hairline()), track.y0, x1, track.y1), reach)
}

fn edge_after(m: &LanesModel, last: i32) -> Option<i32> {
    facts::gap_at(m, last + 1).map(|_| last + 1)
}

fn readout(said: &Said2, rect: Rect, cx: &Ctx<'_>) -> PlacedReadout {
    let st = &cx.styles.heat_lanes;
    let t = cx.fit_whole(&said.text, TypeRole::Data, fits(rect.width()));
    let ink = if said.quiet { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let x = (rect.x1 - t.width).max(rect.x0);
    PlacedReadout { rect, text: Some((x, t, ink)), shown: said.shown }
}

fn place_lane(f: &Frame<'_>, index: &Index, i: usize, (top, height): (f32, f32), said: &Said2, reuse: Option<Vec<PlacedTile>>, cx: &Ctx<'_>) -> PlacedLane {
    let st = &cx.styles.heat_lanes;
    let (m, g) = (f.model, f.geo);
    let key = m.lanes.rows()[i].key.clone();
    let name = facts::lane_name(m, i);
    let blank = |section: Option<ShapedText>| PlacedLane {
        index: i,
        key: key.clone(),
        top,
        height,
        section,
        art: None,
        art_unshown: None,
        name: None,
        name_shown: Shown::Exact,
        name_band: Rect::default(),
        cue: None,
        remove: Rect::default(),
        track: Rect::default(),
        done: Vec::new(),
        live: Vec::new(),
        readout: None,
        spoken: (name.spoken.clone(), String::new(), String::new()),
        signature: (0, None, 0, None),
        done_stamp: Stamp::fresh(),
        live_stamp: Stamp::fresh(),
        done_reach: f32::MIN,
        lifted: false,
    };
    if facts::is_section(m, i) {
        return blank(Some(cx.fit_whole(&name.drawn, TypeRole::Label, fits(g.body.width()))));
    }
    let band_h = if g.stacked { g.label_h } else { height };
    let name_band = Rect::new(g.body.x0, 0.0, if g.stacked { g.body.x1 } else { g.name_x1 }, band_h);
    let mut x = g.body.x0;
    let art = facts::lane_art(m, i).filter(|_| g.flags).map(|a| {
        let r = Rect::from_size(x, f32::midpoint(band_h, -st.flag_h).round(), st.flag_w, st.flag_h);
        x += st.flag_w + st.flag_gap;
        (r, a.clone())
    });
    let art_unshown = art.as_ref().and_then(|(_, a)| unshown(a, cx));
    let ink = if name.look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let value_room = match (g.stacked, g.value) {
        (true, Some((x0, _))) => x0 - st.pad,
        _ => name_band.x1 - st.pad,
    };
    let flag = art.as_ref().is_some_and(|(_, a)| a.is_flag());
    let shaped = cx.fit_name(&name.drawn, TypeRole::Body, fits(value_room - x - st.remove_size), flag, g.names);
    let cue = m.spec.0.drill.as_ref().and_then(|d| d.part(key.as_str())).map(|_| widget_core::paint::drill_cue(cx)).filter(|_| value_room - x - st.remove_size - shaped.width >= widget_core::paint::drill_cue_width(cx));
    let x_after = (x + shaped.width + st.flag_gap).round();
    let remove = if m.spec.0.drilled() { Rect::default() } else { Rect::from_size(x_after, f32::midpoint(band_h, -st.remove_size).round(), st.remove_size, st.remove_size) };
    let track = Rect::new(g.plot.x0, if g.stacked { g.label_h } else { st.track_inset }, g.plot.x1, height - st.track_inset);
    let runs: Vec<&Run> = index.runs(m, &key).collect();
    let next_runs: Vec<&Run> = match (f.next, &f.next_index) {
        (Some(n), Some(ix)) => ix.runs(n, &key).collect(),
        _ => Vec::new(),
    };
    let kept = reuse.is_some();
    let mut done = reuse.unwrap_or_default();
    let mut live = Vec::new();
    let playhead = g.x(m.hour + 1);
    let mut done_reach = f32::MIN;
    for r in &runs {
        if kept && r.end.is_some() {
            continue;
        }
        let t = facts::tile(m, &r.tile);
        let (look, shown) = look_of(&t, &m.spec.0.hidden, f.census, f.series, cx);
        let target = LaneTarget::Run(key.clone(), r.start);
        let parts = facts::pieces(m, r);
        if r.end.is_some() {
            for (part, (a, b)) in parts.into_iter().enumerate() {
                let (rect, reach) = tile_rect(g, track, (a, b), edge_after(m, b), playhead, cx);
                done_reach = done_reach.max(reach);
                done.push(PlacedTile { target: target.clone(), part, rect: rect.into(), look: look.clone(), shown });
            }
        } else {
            let then = f.next.zip(next_runs.iter().find(|n| n.start == r.start && n.tile == r.tile)).map(|(n, nr)| (n, facts::pieces(n, nr))).filter(|(_, p)| p.len() == parts.len());
            for (part, (a, b)) in parts.iter().copied().enumerate() {
                let (rect, _) = tile_rect(g, track, (a, b), edge_after(m, b), playhead, cx);
                let to = then.as_ref().map_or(rect, |(n, p)| tile_rect(g, track, p[part], edge_after(n, p[part].1), g.x(n.hour + 1), cx).0);
                live.push(PlacedTile { target: target.clone(), part, rect: Tween::new(rect, to), look: look.clone(), shown });
            }
        }
    }
    let settled = runs.iter().filter(|r| r.end.is_some()).map(|r| r.last(m.hour)).max();
    for (a, b, why) in facts::uncovered(m, &runs) {
        let (rect, reach) = tile_rect(g, track, (a, b), None, playhead, cx);
        let (look, shown) = if why.is_some() { (TileLook::Hatch, Shown::Missing) } else { (TileLook::Track, Shown::Exact) };
        let tile = PlacedTile { target: LaneTarget::Hole(key.clone(), a), part: 0, rect: rect.into(), look, shown };
        match settled {
            Some(s) if b < s => {
                if !kept {
                    done_reach = done_reach.max(reach);
                    done.push(tile);
                }
            }
            _ => live.push(tile),
        }
    }
    let ro = g.value.map(|(x0, x1)| readout(said, Rect::new(x0, 0.0, x1, band_h), cx));
    let closed = runs.iter().filter(|r| r.end.is_some()).count();
    let last_closed = runs.iter().rev().find(|r| r.end.is_some()).map(|r| Run::key(&r.lane, r.start));
    let signature = (closed, last_closed, runs.len(), runs.last().map(|r| (*r).clone()));
    PlacedLane {
        name: Some((x, band_h, shaped, ink)),
        name_shown: Shown::of(name.look),
        name_band,
        cue: cue.map(|(t, ink)| ((value_room - t.width).round(), t, ink)),
        remove,
        art,
        art_unshown,
        track,
        done,
        live,
        readout: ro,
        spoken: (name.spoken.clone(), said.text.clone(), said.spoken.clone()),
        signature,
        done_reach,
        ..blank(None)
    }
}

fn gap_bridges(model: &LanesModel, geo: &Geo, cx: &Ctx<'_>) -> Vec<Rect> {
    let lanes = (0..model.lanes.len()).filter(|&i| !facts::is_section(model, i)).count();
    if lanes < 1 + 1 || model.spec.0.gaps.is_empty() {
        return Vec::new();
    }
    let playhead = geo.x(model.hour + 1);
    let mut out = Vec::new();
    for gap in model.spec.0.gaps.iter().filter(|g| g.first <= model.hour) {
        let last = gap.last.min(model.hour);
        let x0 = geo.x(gap.first);
        let x1 = geo.x(last + 1).max(x0 + cx.hairline()).min(playhead);
        out.push(Rect::new(x0.min(x1 - cx.hairline()), geo.rows_top, x1, geo.rows_top + geo.viewport));
    }
    out
}

fn hover_hour(model: &LanesModel, geo: &Geo, state: &LanesState) -> Option<(i32, f32)> {
    let at = state.at?;
    if state.drag.as_ref().is_some_and(|d| d.moved) || at.x < geo.plot.x0 || at.x > geo.plot.x1 || at.y < geo.rows_top || at.y > geo.axis.y0 {
        return None;
    }
    let hour = geo.hour_at(at.x);
    if hour > model.hour || hour < model.spec.0.start {
        return None;
    }
    Some((hour, geo.x(hour).clamp(geo.plot.x0, geo.plot.x1)))
}

pub fn layout(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>) -> LanesLayout {
    layout_from(model, next, state, body, cx, None)
}

pub fn relayout(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, HeatLanes>) -> LanesLayout {
    layout_from(model, next, state, body, cx, Some(previous))
}

fn layout_from(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, HeatLanes>>) -> LanesLayout {
    let previous = match previous {
        Some(p) if p.model == model && p.next == next && p.state == state && p.body == body => return p.layout,
        other => other,
    };
    let st = &cx.styles.heat_lanes;
    let seen_lanes: Option<std::collections::HashSet<RowKey>> = previous.as_ref().filter(|p| !p.model.lanes.is_empty()).map(|p| p.model.lanes.rows().iter().map(|r| r.key.clone()).collect());
    let index = Index::of(model, previous.as_ref().map(|p| (&p.layout.index, p.model)));
    let census = match &previous {
        Some(p) if p.model.runs == model.runs && p.model.spec == model.spec && p.model.lanes == model.lanes && p.model.hour == model.hour => p.layout.census.clone(),
        _ => facts::census(model, &index),
    };
    let saids: Vec<Said2> = (0..model.lanes.len())
        .map(|i| {
            if facts::is_section(model, i) {
                return Said2 { text: String::new(), spoken: String::new(), shown: Shown::Exact, quiet: true };
            }
            let runs: Vec<&Run> = index.runs(model, &model.lanes.rows()[i].key).collect();
            said_at(model, &runs, &census, cx)
        })
        .collect();
    let series = legend::categories(&model.spec.0.categories, cx.tokens);
    let legend = Legend { open: state.legend_open, ..legend_of(model, &census, &series, cx) };
    let drilled = model.spec.0.drilled();
    let mut geo = geometry(model, body, &legend, &saids, drilled, cx);
    geo.start = day_of(axis_start(model, &census));
    geo.end = day_of(geo.end.max(geo.start)).saturating_add(widget_core::date::HOURS_PER_DAY - 1);
    let detail_area = drilled.then(|| Rect::new(geo.body.x0, geo.rows_top + geo.lanes_extent + widget_core::list::whole(st.row_gap), geo.body.x1, geo.axis.y0));
    if drilled {
        geo.viewport = geo.viewport.min(geo.lanes_extent);
        geo.extent = geo.lanes_extent;
    }
    let scores = Index::of_scores(model, previous.as_ref().map(|p| (&p.layout.scores, p.model)));
    let mut order = display_order(model, state);
    let resting = tops_of(model, &order, &geo, cx);
    let (scroll, whole) = {
        let track = widget_core::Track::new(geo.extent, geo.viewport, |y| lane_band(&order, &resting, geo.extent, y));
        let scroll = track.clamp(state.list.scroll.at());
        (scroll, track.window(scroll))
    };
    let lifted = dragged(&mut order, model, state, geo.row_h + widget_core::list::whole(st.row_gap), geo.rows_top, scroll);
    let tops = if lifted.is_some() { tops_of(model, &order, &geo, cx) } else { resting };
    let hour_x = |m: &LanesModel| geo.x(m.hour + 1);
    let playhead = Tween::new(hour_x(model), next.map_or(hour_x(model), hour_x));
    let prior_playhead_chip = previous.as_ref().and_then(|p| p.layout.playhead_chip.as_ref());
    let prior_hover_chip = previous.as_ref().and_then(|p| p.layout.hover_chip.as_ref());
    let playhead_chip = (model.hour >= geo.start && model.hour <= geo.end).then(|| date_chip(model.hour, hour_x(model), &geo, prior_playhead_chip, cx)).flatten();
    let hover = hover_hour(model, &geo, state);
    let hover_chip = hover.and_then(|(h, hx)| date_chip(h, hx, &geo, prior_hover_chip, cx));
    let playhead_chip = playhead_chip.filter(|chip| chip.clear_of(hover_chip.as_ref(), cx));
    let chips: Vec<&DateChip> = playhead_chip.iter().chain(hover_chip.iter()).collect();
    let (ticks, grid) = ticks(&geo, &chips, cx);
    let now = geo.value.filter(|_| !geo.stacked).map(|(_, x1)| {
        let text = cx.shape(facts::NOW, TypeRole::Label, None);
        Tick { x: (x1 - text.width).round(), text }
    });
    let legend_marks = match geo.legend {
        Some((r, LegendAt::Side)) => legend::place_column(&legend, r, cx.styles.legend.row_height, st.legend_step_width, st.legend_ramp_radius, cx),
        Some((r, _)) => {
            let max_lines = widget_core::paint::legend_lines(LegendAt::Top, body.height(), cx);
            legend::place(&legend, r, max_lines, st.legend_step_width, st.legend_ramp_radius, cx)
        }
        None => legend::Placed::default(),
    };
    let window_lanes: Vec<&RowKey> = {
        let first = order.partition_point(|&i| tops[i].0 + tops[i].1 <= scroll);
        let end = order.partition_point(|&i| tops[i].0 < scroll + whole).max(first);
        order[first..end].iter().filter(|&&i| !facts::is_section(model, i)).map(|&i| &model.lanes.rows()[i].key).collect()
    };
    let (legend, legend_marks) = match (geo.legend, shown_first(model, &index, &window_lanes, &legend, geo.start)) {
        (Some((r, at)), Some(lead)) if at != LegendAt::Side && legend_marks.hits.iter().any(|(_, id, _)| widget_core::legend_toggle::is_more(id)) => {
            let placed = legend::place(&lead, r, widget_core::paint::legend_lines(LegendAt::Top, body.height(), cx), st.legend_step_width, st.legend_ramp_radius, cx);
            (lead, placed)
        }
        _ => (legend, legend_marks),
    };
    let next_index = next.map(|n| Index::of(n, None));
    let frame = Frame { model, next, next_index, geo: &geo, census: &census, series: &series };
    let mut chrome = Stamp::fresh();
    let mut overlay = Stamp::fresh();
    let mut old: HashMap<RowKey, PlacedLane> = HashMap::new();
    let mut prior: Option<(&LanesModel, bool)> = None;
    let mut prev_index: Option<Index> = None;
    let mut was: Option<(bool, Option<crate::lanes::scores::Detail>, DrillMotion, bool)> = None;
    if let Some(p) = previous {
        let mut pl = p.layout;
        was = Some((p.model.spec.0.drilled(), pl.detail.take(), pl.drill, lane_keys(p.model) == lane_keys(model)));
        let same_ctx = pl.geo == geo && pl.census == census && p.model.spec == model.spec;
        if same_ctx && pl.legend_marks == legend_marks && pl.ticks == ticks && pl.now == now && pl.playhead_chip == playhead_chip {
            chrome = pl.chrome;
        }
        if p.state.draws_as(state) && same_ctx && p.model == model && p.next == next && pl.tops == tops {
            overlay = pl.overlay;
        }
        old = pl.visible.into_iter().map(|l| (l.key.clone(), l)).collect();
        prior = Some((p.model, same_ctx));
        prev_index = Some(pl.index);
    }
    let first = order.partition_point(|&i| tops[i].0 + tops[i].1 <= scroll);
    let end = order.partition_point(|&i| tops[i].0 < scroll + whole).max(first);
    let mut shown: Vec<usize> = order[first..end].to_vec();
    if let Some(i) = lifted.filter(|i| !shown.contains(i)) {
        shown.push(i);
    }
    let mut visible = Vec::with_capacity(shown.len());
    for i in shown {
        let key = &model.lanes.rows()[i].key;
        let held = match (prior, old.remove(key)) {
            (Some((pm, true)), Some(p)) => pm.lanes.position(key).map(|j| (pm, j, p)),
            _ => None,
        };
        let done = held.as_ref().zip(prev_index.as_ref()).and_then(|((pm, j, p), pix)| {
            let head = row_stamp((&model.lanes, i), Some(((&pm.lanes, *j), p.done_stamp)), None, p.height == tops[i].1);
            let closed_now = index.runs(model, key).filter(|r| r.end.is_some());
            let closed_then = pix.runs(pm, key).filter(|r| r.end.is_some());
            let unclamped = p.done_reach <= geo.x(pm.hour + 1) && p.done_reach <= geo.x(model.hour + 1);
            (head == p.done_stamp && unclamped && closed_now.eq(closed_then)).then(|| p.done.clone())
        });
        let mut placed = place_lane(&frame, &index, i, tops[i], &saids[i], done.clone(), cx);
        placed.lifted = lifted == Some(i);
        if let (Some(_), Some((_, _, p))) = (done, held) {
            placed.done_stamp = p.done_stamp;
            placed.done_reach = p.done_reach;
            if placed.live == p.live && placed.readout == p.readout && placed.name == p.name && placed.spoken == p.spoken && placed.lifted == p.lifted {
                placed.live_stamp = p.live_stamp;
            }
        }
        visible.push(placed);
    }
    let gap_bridges = gap_bridges(model, &geo, cx);
    let next_scores = next.map(|n| Index::of_scores(n, None));
    let detail = detail_area.zip(model.lanes.rows().first()).and_then(|(area, lane)| crate::lanes::scores::place(model, next, &scores, next_scores.as_ref(), &lane.key, &geo, area, cx));
    let clip = Rect::new(geo.body.x0, geo.rows_top, geo.body.x1, geo.axis.y0);
    let mut drill = DrillMotion::at_rest(clip.height(), clip, Stamp::fresh());
    if let Some((was_drilled, prev_detail, carried, same_lanes)) = was {
        if prev_detail.is_some() && prev_detail == detail {
            drill.detail_stamp = carried.detail_stamp;
        }
        if was_drilled == drilled && same_lanes {
            drill.entering = carried.entering;
            drill.arrived = carried.arrived;
        } else if was_drilled && !drilled {
            drill.entering = visible.iter().map(|p| p.key.clone()).collect();
        }
    }
    if let Some(seen) = seen_lanes.as_ref().filter(|_| !drilled && drill.entering.is_empty()) {
        let fresh: Vec<RowKey> = visible.iter().filter(|p| p.section.is_none() && !seen.contains(&p.key)).map(|p| p.key.clone()).collect();
        if !fresh.is_empty() {
            drill.arrived = fresh;
        }
    }
    if drilled {
        drill.grow = model.lanes.rows().first().and_then(|r| visible.iter().find(|p| p.key == r.key)).map(|p| Rect::new(geo.body.x0, geo.rows_top + p.top - scroll, geo.body.x1, geo.rows_top + p.top - scroll + p.height));
    }
    LanesLayout {
        geo,
        scroll,
        whole,
        tops,
        order,
        window: (first, end),
        index,
        census,
        legend,
        legend_marks,
        ticks,
        grid,
        playhead_chip,
        now,
        hover,
        hover_chip,
        gap_bridges,
        visible,
        scores,
        detail,
        drill,
        playhead,
        chrome,
        overlay,
        tip_lanes: st.tip_lane_count as usize,
    }
}

fn shown_first(model: &LanesModel, index: &Index, lanes: &[&RowKey], legend: &Legend, from: i32) -> Option<Legend> {
    let mut seen: Vec<&Arc<str>> = Vec::new();
    for key in lanes {
        for r in index.runs(model, key).filter(|r| r.last(model.hour) >= from) {
            let keys: Vec<&Arc<str>> = match &r.tile {
                crate::lanes::model::Tile::Category(k) => vec![k],
                crate::lanes::model::Tile::Parts(parts) => parts.iter().map(|(k, _)| k).collect(),
                crate::lanes::model::Tile::Level(_) => Vec::new(),
            };
            for k in keys {
                if !seen.contains(&k) {
                    seen.push(k);
                }
            }
        }
    }
    let mut entries = legend.entries.clone();
    entries.sort_by_key(|e| !e.id.as_ref().is_some_and(|id| seen.contains(&id)));
    (entries != legend.entries).then(|| Legend { entries, ..legend.clone() })
}

pub fn dropped_order(model: &LanesModel, layout: &LanesLayout) -> Vec<RowKey> {
    layout.order.iter().map(|&i| model.lanes.rows()[i].key.clone()).collect()
}
