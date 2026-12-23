use widget_core::Resolve;
use widget_core::hash::HashMap;
use std::sync::Arc;

use scene_marks::{Color, Key, Point, Rect, Role, ShapedText, Stamp, Tween};
use widget_core::art::unshown;
use widget_core::ctx::{Ctx, FlagSet, baseline, mix, shifted};
use widget_core::date_chip::DateChip;
use widget_core::fit::sample_widest_with;
use widget_core::model::{Paint, RowKey};
use widget_core::series::{Dealt, SeriesColours};
use widget_core::legend_at::LegendAt;
use widget_core::paint::{LegendEntry, Pattern, Swatch, legend_height, missing_stub};
use widget_core::stamp::{logged_unchanged, row_stamp, unchanged};
use widget_core::{Drawn, ListState, Look, Previous, Rows, Shown, TextValue};

use crate::axis::{Tick, ticks};
use crate::facts::{self, GapFacts, LaneFacts, RunFacts, said};
use crate::family::Timeline;
use crate::model::{Height, Kind, L, Opens, R, Shape, Since, TimelineModel, Tone, Until, end_of, kind_of, lane_of, opens_of, start_of};
use crate::window::{Room, Scale, Span, Zoom, hour_at, shown, x_of};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TimelineTarget {
    Lane(RowKey),
    Run(RowKey, RowKey),
    Gap(RowKey, i32),
    Blank(RowKey, i32),
    Toggle(RowKey),
    Legend(RowKey),
}

impl TimelineTarget {
    pub fn lane(&self) -> &RowKey {
        match self {
            TimelineTarget::Lane(k) | TimelineTarget::Run(k, _) | TimelineTarget::Gap(k, _) | TimelineTarget::Blank(k, _) | TimelineTarget::Toggle(k) | TimelineTarget::Legend(k) => k,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimelineState {
    pub list: ListState<TimelineTarget>,
    pub zoom: Option<Zoom>,
    pub flipped: Vec<RowKey>,
    pub legend_open: bool,
    pub expanded: bool,
    pub shut: Vec<RowKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Rect { rect: Tween<Rect>, radius: f32, ink: Color },
    Outline { rect: Tween<Rect>, radius: f32, ink: Color },
    Hatch { rect: Tween<Rect>, radius: f32 },
    Stripes { rect: Tween<Rect>, radius: f32 },
    Line { ends: Tween<(Point, Point)>, width: f32, ink: Color },
    Text { origin: Tween<Point>, text: ShapedText, ink: Color },
    Art { rect: Rect, art: widget_core::Art, radius: f32, alone: bool },
    Plated { rect: Rect, art: widget_core::Art },
    Ring { rect: Rect },
    Chip(DateChip),
    Diamond { centre: Point, half: f32, fill: Color, edge: Color, stroke: f32 },
    Own(Option<TimelineTarget>),
    Area { target: TimelineTarget, rect: Rect },
    Node { key: Key, role: Role, rect: Rect, name: String, value: Option<(String, String)>, parent: Key },
    Shown { subject: Arc<str>, fact: String, shown: Shown },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub compact: bool,
    pub stacked: bool,
    pub label: (f32, f32),
    pub plot: (f32, f32),
    pub outcome: Option<(f32, f32)>,
    pub legend: Option<Rect>,
    pub placed: LegendAt,
    pub top: f32,
    pub axis: Rect,
    pub rows_top: f32,
    pub viewport: f32,
    pub names: (FlagSet, FlagSet),
    pub alone: Arc<[usize]>,
    pub inline: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub index: usize,
    pub top: f32,
    pub height: f32,
    pub depth: u32,
    pub open: Option<bool>,
    pub heading: bool,
    pub inline: bool,
    pub place: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunCache {
    pub key: RowKey,
    pub at: usize,
    pub label: Option<(ShapedText, Look)>,
    pub speech: String,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub key: RowKey,
    pub top: f32,
    pub height: f32,
    pub kind: Kind,
    pub depth: u32,
    pub place: (u32, u32),
    pub spans_plot: bool,
    pub run_offset: f32,
    pub flags: (bool, bool, Option<bool>),
    pub head: Vec<Mark>,
    pub head_stamp: Stamp,
    pub lit: Option<Rect>,
    pub unshown: Vec<Arc<str>>,
    pub spoken: (String, String, String),
    pub runs: Vec<Mark>,
    pub runs_stamp: Stamp,
    pub runs_basis: Basis,
    pub live: Vec<Mark>,
    pub live_stamp: Stamp,
    pub edges: Vec<Mark>,
    pub edge_stamp: Stamp,
    pub edge_at: Option<Tween<f32>>,
    pub arts: Vec<RunArt>,
    pub points: Vec<RunPoint>,
    pub cache: Vec<RunCache>,
    pub live_basis: Option<LiveBasis>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveBasis {
    pub origin: i32,
    pub hour: i32,
    pub next_hour: Option<i32>,
    pub bucket: i32,
    pub height: f32,
    pub ends: Vec<(i32, bool)>,
    pub fits: Vec<Place>,
    pub inside: Vec<bool>,
    pub arts: Vec<bool>,
    pub blank: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Basis {
    pub bucket: i32,
    pub step: i32,
    pub origin: i32,
    pub height: f32,
    pub kind: Kind,
    pub fits: Vec<Place>,
    pub inside: Vec<bool>,
    pub arts: Vec<bool>,
    pub blanks: Vec<(i32, i32)>,
    pub gaps: Vec<(i32, i32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunArt {
    pub key: Key,
    pub at: f32,
    pub rect: Rect,
    pub art: widget_core::Art,
    pub stamp: Stamp,
}

impl RunArt {
    fn same(&self, other: &RunArt) -> bool {
        self.key == other.key && self.at == other.at && self.rect == other.rect && self.art == other.art
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunPoint {
    pub key: Key,
    pub at: f32,
    pub marks: Vec<Mark>,
    pub stamp: Stamp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Hidden,
    After,
    Inside { room: f32, from: i32 },
}

#[derive(Clone, Debug, Default)]
pub struct Index {
    pub by_lane: HashMap<RowKey, Vec<RowKey>>,
    pub count: usize,
    pub dropped: u64,
}

fn same_key(a: &RowKey, b: &RowKey) -> bool {
    Arc::ptr_eq(&a.0, &b.0) || a == b
}

impl Index {
    fn build(m: &TimelineModel) -> Index {
        let mut ix = Index { dropped: m.runs.dropped(), ..Index::default() };
        ix.extend(m, 0);
        ix
    }

    fn extend(&mut self, m: &TimelineModel, from: usize) {
        for row in m.runs.rows().skip(from) {
            if let Some(l) = lane_of(row) {
                self.by_lane.entry(l.clone()).or_default().push(row.key.clone());
            }
        }
        self.count = m.runs.len();
    }

    fn follow(mut self, before: &TimelineModel, m: &TimelineModel) -> Index {
        let (was, now) = (&before.runs, &m.runs);
        let lane = |a: &widget_core::model::Row, b: &widget_core::model::Row| match (lane_of(a), lane_of(b)) {
            (Some(x), Some(y)) => same_key(x, y),
            (x, y) => x.is_none() && y.is_none(),
        };
        let same = self.count == was.len() && self.dropped == was.dropped() && now.dropped() == was.dropped() && now.len() >= was.len() && was.rows().zip(now.rows()).all(|(a, b)| same_key(&a.key, &b.key) && lane(a, b));
        if !same {
            return Index::build(m);
        }
        let from = self.count;
        self.extend(m, from);
        self
    }

    pub fn runs(&self, lane: &RowKey) -> &[RowKey] {
        self.by_lane.get(lane).map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decor {
    pub marks: Vec<Mark>,
    pub stamp: Stamp,
}

impl Decor {
    fn keep(marks: Vec<Mark>, before: Option<Decor>) -> Decor {
        match before {
            Some(b) if b.marks == marks => b,
            _ => Decor { marks, stamp: Stamp::fresh() },
        }
    }
}

#[derive(Clone, Debug)]
pub struct TimelineLayout {
    pub body: Rect,
    pub every: bool,
    pub geo: Geometry,
    pub hour: i32,
    pub origin: i32,
    pub room: Room,
    pub window: Span,
    pub next_window: Option<Span>,
    pub next_hour: Option<i32>,
    pub scale: Option<Scale>,
    pub lines: Vec<Line>,
    pub vis: Vec<u32>,
    pub extent: f32,
    pub scroll: f32,
    pub whole: f32,
    pub placed: Vec<Placed>,
    pub index: Index,
    pub axis: Decor,
    pub axis_step: Option<(i32, widget_core::date_axis::Step)>,
    pub sliding: bool,
    pub gaps: Decor,
    pub legend: Option<(Rect, Vec<LegendEntry>, Stamp)>,
    pub legend_stops: Vec<(TimelineTarget, Rect)>,
    pub playhead: Decor,
    pub chip: Option<DateChip>,
    pub focus: Decor,
    pub empty: Option<Decor>,
    pub natural: widget_core::natural::Natural,
    pub series: Dealt<u8>,
    pub alike: Vec<Paint>,
}

impl TimelineLayout {
    pub fn rows<'a>(&'a self, model: &'a TimelineModel) -> RowsOf<'a> {
        RowsOf { model, layout: self }
    }

    pub fn placed(&self, key: &RowKey) -> Option<&Placed> {
        self.placed.iter().find(|p| &p.key == key)
    }

    pub fn lane_rect(&self, line: &Line) -> Rect {
        let y = self.geo.rows_top + line.top - self.scroll;
        Rect::new(self.body.x0, y, self.body.x1, y + line.height)
    }

    pub fn line_of(&self, key: &RowKey, model: &TimelineModel) -> Option<&Line> {
        let i = model.lanes.position(key)?;
        let v = *self.vis.get(i)?;
        self.lines.get(usize::try_from(v).ok()?)
    }

    pub fn blank(&self, model: &TimelineModel, lane: &RowKey, first: i32) -> Option<(i32, i32)> {
        let i = model.lanes.position(lane)?;
        facts::lane(&model.lanes, i).blank?;
        let now = model.hour.saturating_add(1);
        let runs = self.index.runs(lane).iter().filter_map(|k| model.runs.row(k)).filter_map(|r| Some((i32::try_from(start_of(r)?).ok()?, end_of(r).and_then(|e| i32::try_from(e).ok()).map_or(now, |e| e.saturating_add(1)))));
        facts::blanks(runs, &model.spec.0, model.hour).into_iter().find(|s| s.0 == first)
    }

    pub fn x(&self, hour: i32) -> f32 {
        x_of(self.window, self.geo.plot, hour)
    }

    pub fn hour_at(&self, x: f32) -> i32 {
        hour_at(self.window, self.geo.plot, x)
    }



    pub fn drawn(&self) -> Vec<Drawn> {
        let groups = self.placed.iter().flat_map(|p| p.head.iter().chain(&p.runs).chain(&p.live));
        let rest = self.gaps.marks.iter().chain(self.empty.iter().flat_map(|e| &e.marks));
        groups
            .chain(rest)
            .filter_map(|m| match m {
                Mark::Shown { subject, fact, shown } => Some(Drawn { subject: subject.clone(), fact: fact.clone(), shown: *shown }),
                _ => None,
            })
            .collect()
    }
}


pub struct RowsOf<'a> {
    model: &'a TimelineModel,
    layout: &'a TimelineLayout,
}

impl Rows<TimelineTarget> for RowsOf<'_> {
    fn len(&self) -> usize {
        self.layout.lines.len()
    }

    fn target(&self, index: usize) -> TimelineTarget {
        let i = self.layout.lines[index].index;
        TimelineTarget::Lane(self.model.lanes.rows()[i].key.clone())
    }

    fn position(&self, target: &TimelineTarget) -> Option<usize> {
        if let TimelineTarget::Legend(id) = target {
            return self.layout.legend.as_ref().is_some_and(|(_, entries, _)| entries.iter().any(|e| e.id.as_deref() == Some(id.as_str()))).then_some(0);
        }
        let i = self.model.lanes.position(target.lane())?;
        let v = usize::try_from(*self.layout.vis.get(i)?).ok()?;
        let line = self.layout.lines.get(v)?;
        if line.heading {
            return None;
        }
        match target {
            TimelineTarget::Legend(_) => None,
            TimelineTarget::Lane(_) => Some(v),
            TimelineTarget::Toggle(_) => line.open.map(|_| v),
            TimelineTarget::Run(lane, run) => self.model.runs.row(run).filter(|r| lane_of(r) == Some(lane)).map(|_| v),
            TimelineTarget::Gap(_, first) => self.model.spec.0.gaps.iter().any(|g| g.kind.is_gap() && g.first == *first).then_some(v),
            TimelineTarget::Blank(lane, first) => self.layout.blank(self.model, lane, *first).map(|_| v),
        }
    }

    fn is_heading(&self, index: usize) -> bool {
        self.layout.lines[index].heading
    }

    fn span(&self, index: usize) -> (f32, f32) {
        let l = &self.layout.lines[index];
        (l.top, l.height)
    }

    fn name(&self, index: usize) -> &str {
        let i = self.layout.lines[index].index;
        facts::lane(&self.model.lanes, i).name.text().map_or("", |t| t.as_str())
    }

    fn viewport(&self) -> f32 {
        self.layout.geo.viewport
    }

    fn extent(&self) -> f32 {
        self.layout.extent
    }
}

pub fn compact(model: &TimelineModel, body: Rect, cx: &Ctx<'_>) -> bool {
    model.spec.0.height == Height::Compact || body.width().max(0.0) < cx.styles.timeline.compact_below
}

pub fn geometry(body: Rect, compact: bool, any_outcome: bool, legend_entries: &[LegendEntry], cx: &Ctx<'_>) -> Geometry {
    geometry_for(body, compact, any_outcome, (legend_entries, LegendAt::Top), (Labels::default(), None), cx)
}

fn geometry_for(full: Rect, compact: bool, any_outcome: bool, (legend_entries, placed): (&[LegendEntry], LegendAt), (labels, desired_outcome): (Labels, Option<f32>), cx: &Ctx<'_>) -> Geometry {
    let st = &cx.styles.timeline;
    let placed = if legend_entries.is_empty() { LegendAt::Top } else { placed.shown(widget_core::paint::wide(full, cx)) };
    let side_w = cx.styles.legend.side_width.min(full.width().max(0.0));
    let band = if legend_entries.is_empty() || placed == LegendAt::Side { 0.0 } else { legend_height(legend_entries, full.width().max(0.0), full.height(), None, cx) };
    let body = match placed {
        LegendAt::Side => Rect::new(full.x0, full.y0, (full.x1 - side_w - cx.styles.legend.entry_gap).max(full.x0), full.y1),
        LegendAt::Bottom => Rect::new(full.x0, full.y0, full.x1, full.y1 - band),
        LegendAt::Top => full,
    };
    let w = body.width().max(0.0);
    let keep = cx.styles.frame.time_plot_least;
    let wanted = |desired: Option<f32>, standard: f32| desired.filter(|d| *d > 0.0).unwrap_or(standard);
    let roomy = |d: Option<f32>| d.is_some_and(|d| d.ceil() <= w - st.plot_gap - cx.styles.frame.named_time_plot_least);
    let share = cx.styles.frame.named_time_plot_least.min((w * cx.styles.frame.plot_least_ratio).floor()).max(keep);
    let flag_room = (w - st.plot_gap - share).floor();
    let cut_names = labels.flagged && cx.names && !roomy(labels.stacked) && labels.least.is_some_and(|l| l.ceil() <= flag_room);
    let named = cx.names && (roomy(labels.stacked) || cut_names);
    let (desired_label, inline) = match () {
        () if labels.flagged && !named => (labels.bare, false),
        () if cut_names => (labels.stacked.map(|s| s.min(flag_room)), false),
        () if roomy(labels.named) => (labels.named, true),
        () if roomy(labels.titled) => (labels.titled, true),
        () => (labels.stacked, false),
    };
    let stacked = w < cx.styles.frame.compact_width && labels.stacked.is_some();
    let label_w = if stacked { w } else { widget_core::fit::label_beside(w - st.plot_gap, wanted(desired_label, if compact { st.label_min } else { st.label_width }), share) };
    let has_outcome = !compact && w >= st.outcome_min_width && any_outcome;
    let outcome_w = if has_outcome { widget_core::fit::label_beside(w - label_w - st.plot_gap - st.outcome_gap, wanted(desired_outcome, st.outcome_width), cx.styles.frame.named_time_plot_least) } else { 0.0 };
    let has_outcome = has_outcome && outcome_w >= st.label_min;
    let plot0 = if stacked { body.x0 } else { body.x0 + label_w + st.plot_gap };
    let plot1 = (body.x1 - if has_outcome { outcome_w + st.outcome_gap } else { 0.0 }).max(plot0 + st.plot_min);
    let outcome = has_outcome.then(|| (plot1 + st.outcome_gap, body.x1));
    let mut y = body.y0;
    let legend = (!legend_entries.is_empty()).then(|| match placed {
        LegendAt::Top => {
            let r = Rect::new(body.x0, y, body.x1, y + band);
            y += band;
            r
        }
        LegendAt::Bottom => Rect::new(full.x0, full.y1 - band, full.x1, full.y1),
        LegendAt::Side => {
            let rows = widget_core::paint::legend_rows_at(legend_entries, side_w, None, LegendAt::Side, cx).len();
            Rect::new(full.x1 - side_w, full.y0 + st.top_pad, full.x1, (full.y0 + st.top_pad + rows as f32 * cx.styles.legend.row_height).min(full.y1))
        }
    });
    let axis = Rect::new(body.x0, (body.y1 - st.axis_height).max(y), body.x1, body.y1);
    let rows_top = y + st.top_pad;
    let viewport = (axis.y0 - rows_top).max(0.0);
    Geometry { compact, stacked, label: (body.x0, body.x0 + label_w), plot: (plot0, plot1), outcome, legend, placed, top: y, axis, rows_top, viewport, names: (FlagSet::Named, FlagSet::Named), alone: Arc::from([]), inline }
}

impl Geometry {
    fn opening(self, lines: &[Line], body: Rect, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.timeline;
        if self.stacked {
            return self;
        }
        let Some(first) = lines.first().filter(|_| self.top <= body.y0) else { return self };
        let two = !first.heading && !first.inline && !self.compact && first.height > st.lane_height_compact;
        let mid = f32::midpoint(first.height.min(st.lane_height), 0.0);
        let line = if two { mid - st.name_rise } else { mid };
        let rows_top = self.top + cx.styles.frame.first_line_y - line;
        Geometry { rows_top, viewport: (self.axis.y0 - rows_top).max(0.0), ..self }
    }

    fn fitted(self, extent: f32, cx: &Ctx<'_>) -> Self {
        if extent >= self.viewport {
            return self;
        }
        let y0 = (self.rows_top + extent).ceil();
        let axis = Rect::new(self.axis.x0, y0, self.axis.x1, y0 + cx.styles.timeline.axis_height.min(self.axis.height()));
        Geometry { axis, viewport: extent.max(0.0), ..self }
    }
}

fn cue_width(row: &widget_core::model::Row, cx: &Ctx<'_>) -> f32 {
    if crate::model::detail_of(row).is_some_and(|(endpoint, _)| cx.offers(endpoint)) { widget_core::paint::drill_cue_width(cx) } else { 0.0 }
}

fn indent(line: &Line, lane: &LaneFacts<'_>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.timeline;
    st.indent * line.depth as f32 + if line.depth > 0 && lane.flag.is_some() { st.media_gap } else { 0.0 }
}

fn label_inset(line: &Line, lane: &LaneFacts<'_>, row: &widget_core::model::Row, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.timeline;
    let chevron = if line.open.is_some() { st.chevron_width + st.chevron_gap } else { 0.0 };
    let art = if lane.flag.is_some() {
        st.flag_w + st.media_gap
    } else if lane.icon.is_some() {
        st.icon_size + st.media_gap
    } else if lane.swatch.is_some() {
        st.swatch_size + st.media_gap
    } else {
        0.0
    };
    indent(line, lane, cx) + chevron + art + cue_width(row, cx)
}

fn pair_rooms(room: f32, name: f32, fixed: f32, pair: f32) -> (f32, f32) {
    let shared = (room - fixed).max(0.0);
    let name_room = if name + fixed + pair <= room { room - fixed - pair } else { name.min(shared) };
    (name_room.max(0.0), (shared - name_room).max(0.0))
}

fn names_beside_flags(model: &TimelineModel, lines: &[Line], geo: &Geometry, cx: &Ctx<'_>) -> (FlagSet, Arc<[usize]>, FlagSet) {
    let st = &cx.styles.timeline;
    let t = &model.lanes;
    let font = cx.ty(st.name_font);
    let sep_w = cx.text.width("\u{2013}", &cx.ty(st.sub_font));
    let flag = |a: Option<&widget_core::Art>| a.is_some_and(widget_core::Art::is_flag);
    let (mut names, mut pairs): (Vec<(usize, String, f32)>, Vec<(String, f32)>) = (Vec::new(), Vec::new());
    for line in lines {
        let row = &t.rows()[line.index];
        let lane = facts::lane(t, line.index);
        if line.heading || kind_of(row) == Some(Kind::Group) {
            continue;
        }
        let room = geo.label.1 - geo.label.0 - label_inset(line, &lane, row, cx);
        let name = said(lane.name, facts::NAME).drawn;
        let a = cx.text.width(&name, &font);
        let (name_room, pair) = match lane.pair.map(|p| said(p, facts::NAME)) {
            Some(p) if p.look != Look::Figure => (f32::midpoint(0.0, room), None),
            Some(p) => {
                let fixed = st.pair_gap + sep_w + st.pair_gap + if lane.pair_flag.is_some() { st.flag_w + st.media_gap } else { 0.0 };
                let (name_room, pair_room) = pair_rooms(room, a, fixed, cx.text.width(&p.drawn, &font));
                (name_room, Some((p.drawn, pair_room)))
            }
            None => (room, None),
        };
        if flag(lane.pair_flag)
            && let Some(pair) = pair
        {
            pairs.push(pair);
        }
        if flag(lane.flag) {
            names.push((line.index, name, name_room));
        }
    }
    let least = cx.least_widths(&names.iter().map(|(_, name, _)| name.as_str()).collect::<Vec<_>>(), st.name_font);
    let fits: Vec<bool> = names.iter().zip(&least).map(|((_, name, room), &least)| name.is_empty() || least <= *room).collect();
    let set = FlagSet::all(cx.names && (fits.is_empty() || fits.contains(&true)));
    let mut alone: Vec<usize> = if set.named() { names.iter().zip(&fits).filter(|&(_, &fits)| !fits).map(|((row, ..), _)| *row).collect() } else { Vec::new() };
    alone.sort_unstable();
    (set, Arc::from(alone), cx.flag_set(pairs.iter().map(|(name, room)| (name.as_str(), *room)), st.name_font))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Labels {
    named: Option<f32>,
    titled: Option<f32>,
    stacked: Option<f32>,
    bare: Option<f32>,
    least: Option<f32>,
    flagged: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Widths {
    named: f32,
    titled: f32,
    stacked: f32,
    bare: f32,
}

fn desired_label_width(model: &TimelineModel, lines: &[Line], index: &Index, compact: bool, cx: &Ctx<'_>) -> Labels {
    let st = &cx.styles.timeline;
    let t = &model.lanes;
    let sample = cx.styles.frame.label_sample_count as usize;
    let name_style = cx.ty(st.name_font);
    let sub_style = cx.ty(st.sub_font);
    let sep_w = cx.text.width("\u{2013}", &sub_style);
    let listed = |line: &Line| {
        let row = &t.rows()[line.index];
        !(line.heading || (kind_of(row) == Some(Kind::Group) && index.runs(&row.key).is_empty()))
    };
    let widths = |line: &Line| -> Widths {
        if !listed(line) {
            return Widths::default();
        }
        let lane = facts::lane(t, line.index);
        let chrome = label_inset(line, &lane, &t.rows()[line.index], cx);
        let font = if lane.kind == Kind::Group { cx.ty(scene_style::TypeRole::BodyStrong) } else { name_style };
        let name_w = lane.name.text().map_or(0.0, |s| cx.text.width(s.as_str(), &font));
        let sub_w = if compact {
            0.0
        } else {
            lane.sub.map_or(0.0, |s| {
                let f = said(s, facts::DETAIL);
                let stub = if f.look.is_missing() { cx.styles.missing.stub_width + cx.styles.missing.gap } else { 0.0 };
                let icon = if lane.sub_icon.is_some() { st.sub_icon_size + st.pair_gap } else { 0.0 };
                icon + stub + cx.text.width(&f.drawn, &sub_style)
            })
        };
        let pair_flag = lane.pair.map_or(0.0, |_| st.pair_gap + sep_w + st.pair_gap + if lane.pair_flag.is_some() { st.flag_w + st.media_gap } else { 0.0 });
        let pair_w = lane.pair.map_or(0.0, |p| pair_flag + p.text().map_or(0.0, |s| cx.text.width(s.as_str(), &name_style)));
        let titled_sub = if lane.kind == Kind::Lane { sub_w.min((name_w + pair_w).max(st.label_width - chrome)) } else { sub_w };
        let named = |sub_w: f32, inline: bool| match lane.kind {
            Kind::Group if sub_w > 0.0 && lane.pair.is_none() => {
                let text = if inline { name_w + st.media_gap + sub_w } else { name_w.max(sub_w) };
                (chrome + text).min(st.label_width)
            }
            Kind::Group if inline && sub_w > 0.0 => chrome + name_w + pair_w + st.media_gap + sub_w,
            _ => chrome + (name_w + pair_w).max(sub_w),
        };
        let bare = match lane.kind {
            Kind::Group if compact => named(sub_w, false).min(st.label_min),
            Kind::Group => named(sub_w, false),
            _ => chrome + pair_flag.max(titled_sub),
        };
        Widths { named: named(sub_w, true), titled: named(titled_sub, true), stacked: named(titled_sub, false), bare }
    };
    let label_len = |line: &Line, named: bool| {
        if !listed(line) {
            return 0;
        }
        let lane = facts::lane(t, line.index);
        let sub = if compact { 0 } else { lane.sub.map_or(0, |s| said(s, facts::DETAIL).drawn.len()) };
        if !named && lane.kind != Kind::Group {
            return sub + 1;
        }
        let name = lane.name.text().map_or(0, |s| s.as_str().len());
        let pair = lane.pair.and_then(TextValue::text).map_or(0, |s| s.as_str().len());
        (name + pair).max(sub) + 1
    };
    let widest = |of: fn(&Widths) -> f32, named: bool| sample_widest_with(lines, sample, |line| label_len(line, named), |line| of(&widths(line)));
    let (named, titled, stacked, bare) = (widest(|w| w.named, true), widest(|w| w.titled, true), widest(|w| w.stacked, true), widest(|w| w.bare, false));
    let least = least_label_width(model, lines, &listed, cx);
    let mut named_lanes = lines.iter().filter(|line| listed(line) && kind_of(&t.rows()[line.index]) != Some(Kind::Group) && facts::lane(t, line.index).name.text().is_some()).peekable();
    let flagged = named_lanes.peek().is_some() && named_lanes.all(|line| facts::lane(t, line.index).flag.is_some_and(widget_core::Art::is_flag));
    let some = |w: f32| (w > 0.0).then_some(w);
    Labels { named: some(named), titled: some(titled), stacked: some(stacked), bare: some(bare), least: some(least).filter(|l| l.is_finite()), flagged }
}

fn least_label_width(model: &TimelineModel, lines: &[Line], listed: &dyn Fn(&Line) -> bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.timeline;
    let t = &model.lanes;
    let shown: Vec<&Line> = lines.iter().filter(|line| listed(line) && kind_of(&t.rows()[line.index]) != Some(Kind::Group)).collect();
    let names: Vec<&str> = shown.iter().map(|line| facts::lane(t, line.index).name.text().map_or("", |s| s.as_str())).collect();
    let pairs: Vec<&str> = shown.iter().map(|line| facts::lane(t, line.index).pair.and_then(TextValue::text).map_or("", |s| s.as_str())).collect();
    let (name_least, pair_least) = (cx.least_widths(&names, st.name_font), cx.least_widths(&pairs, st.name_font));
    let sep_w = cx.text.width("\u{2013}", &cx.ty(st.sub_font));
    shown
        .iter()
        .enumerate()
        .map(|(k, line)| {
            let lane = facts::lane(t, line.index);
            let chrome = label_inset(line, &lane, &t.rows()[line.index], cx);
            let pair = lane.pair.map_or(0.0, |_| st.pair_gap + sep_w + st.pair_gap + if lane.pair_flag.is_some() { st.flag_w + st.media_gap } else { 0.0 } + pair_least[k]);
            chrome + name_least[k] + pair
        })
        .fold(f32::INFINITY, f32::min)
}

fn desired_outcome_width(model: &TimelineModel, lines: &[Line], compact: bool, cx: &Ctx<'_>) -> Option<f32> {
    if compact {
        return None;
    }
    let t = &model.lanes;
    let style = cx.ty(cx.styles.timeline.outcome_font);
    let said = |line: &Line| facts::lane(t, line.index).outcome.and_then(TextValue::text).map(|s| s.as_str());
    let widest = sample_widest_with(lines, cx.styles.frame.label_sample_count as usize, |line| said(line).map_or(0, str::len), |line| said(line).map_or(0.0, |s| cx.text.width(s, &style)));
    (widest > 0.0).then_some(widest)
}


pub fn series_of(model: &TimelineModel, tokens: &scene_style::Tokens) -> Dealt<u8> {
    let mut paints: widget_core::hash::HashSet<Paint> = model.spec.0.legend.iter().filter_map(|e| e.paint).collect();
    paints.extend(model.runs.rows().filter_map(|r| r.cells.get(R::Paint.at()).and_then(widget_core::model::Cell::paint)));
    paints.extend(model.lanes.rows().iter().filter_map(|r| r.cells.get(L::Swatch.at()).and_then(widget_core::model::Cell::paint)));
    SeriesColours::new(tokens).deal(paints.into_iter().map(|p| (if let Paint::Series(s) = p { s } else { 0 }, p)).collect::<Vec<_>>())
}

pub fn alike_of(model: &TimelineModel, series: &Dealt<u8>, cx: &Ctx<'_>) -> Vec<Paint> {
    let seen = |c: Color| scene_style::Seen::of(scene_style::Srgb8::new(c.r(), c.g(), c.b()));
    let legend = model.spec.0.legend.iter().filter_map(|e| e.paint);
    let runs = model.runs.rows().filter_map(|r| r.cells.get(R::Paint.at()).and_then(widget_core::model::Cell::paint));
    let (mut kept, mut alike): (Vec<(Paint, scene_style::Seen)>, Vec<Paint>) = (Vec::new(), Vec::new());
    for p in legend.chain(runs).filter_map(|p| drawn(series, Some(p))) {
        if kept.iter().any(|(k, _)| *k == p) || alike.contains(&p) {
            continue;
        }
        let colour = seen(ink_of(Some(p), cx));
        if matches!(p, Paint::Recorded(_)) && kept.iter().any(|(_, c)| !c.apart(colour)) {
            alike.push(p);
        } else {
            kept.push((p, colour));
        }
    }
    alike
}

fn drawn(series: &Dealt<u8>, paint: Option<Paint>) -> Option<Paint> {
    match paint? {
        p @ Paint::Series(s) => series.paint(&s, p),
        p => Some(p),
    }
}

fn pattern(paint: Option<Paint>, alike: &[Paint]) -> Pattern {
    if paint.is_some_and(|p| alike.contains(&p)) { Pattern::Striped } else { Pattern::Solid }
}

impl TimelineLayout {
    pub(crate) fn swatch(&self, paint: Paint) -> Option<Swatch> {
        let colour = drawn(&self.series, Some(paint))?;
        Some(Swatch::Paint(colour, pattern(Some(colour), &self.alike)))
    }
}

pub fn legend_entries(model: &TimelineModel, series: &Dealt<u8>, alike: &[Paint], cx: &Ctx<'_>) -> Vec<LegendEntry> {
    let spec = &model.spec.0;
    let mut out = Vec::new();
    let labels: std::collections::BTreeSet<&str> = spec.gaps.iter().filter(|g| g.kind.is_gap()).map(|g| g.kind.label()).collect();
    for label in labels {
        out.push(LegendEntry { hatched: true, ..LegendEntry::new(label, Color::TRANSPARENT) });
    }
    for e in &spec.legend {
        let paint = drawn(series, e.paint);
        let colour = ink_of(paint, cx);
        let pattern = pattern(paint, alike);
        out.push(LegendEntry { pattern, ..LegendEntry::new(said(&e.label, facts::LABEL).drawn, colour).toggles(e.id(), &spec.hidden) });
    }
    out
}

fn lines(model: &TimelineModel, state: &TimelineState, (compact, every): (bool, bool), cx: &Ctx<'_>) -> (Vec<Line>, Vec<u32>, bool, u32) {
    let st = &cx.styles.timeline;
    let t = &model.lanes;
    let n = t.len();
    let mut vis = vec![u32::MAX; n];
    let mut open = vec![false; n];
    let mut hidden = vec![false; n];
    let mut depth = vec![0u32; n];
    let mut out = Vec::with_capacity(n);
    let mut any_outcome = false;
    let mut places = 0u32;
    for (i, row) in t.rows().iter().enumerate() {
        let cell = |l: L| &row.cells[l.at()];
        any_outcome |= cell(L::Outcome).text().is_some();
        if let Some(p) = cell(L::Parent).key().and_then(|p| t.position(p)) {
            hidden[i] = hidden[p] || !open[p];
            depth[i] = depth[p].saturating_add(1);
        }
        let is_open = opens_of(row).map(|o| if every { !state.shut.contains(&row.key) } else { (o == Opens::Open) != state.flipped.contains(&row.key) });
        open[i] = is_open.unwrap_or(false);
        if hidden[i] {
            continue;
        }
        let kind = kind_of(row).unwrap_or(Kind::Lane);
        let height = match kind {
            Kind::Heading => st.heading_height,
            Kind::Group if cell(L::Sub).text().is_some() => st.lane_height,
            _ if compact || cell(L::Sub).text().is_none() => st.lane_height_compact,
            _ => st.lane_height,
        };
        vis[i] = u32::try_from(out.len()).unwrap_or(u32::MAX);
        if kind != Kind::Heading {
            places = places.saturating_add(1);
        }
        out.push(Line { index: i, top: 0.0, height, depth: depth[i], open: is_open, heading: kind == Kind::Heading, inline: false, place: if kind == Kind::Heading { 0 } else { places } });
    }
    (out, vis, any_outcome, places)
}

fn fit_group(line: &mut Line, model: &TimelineModel, width: f32, geo: &Geometry, cx: &Ctx<'_>) {
    let st = &cx.styles.timeline;
    let lane = facts::lane(&model.lanes, line.index);
    let Some(sub) = lane.sub else { return };
    let room = (width - label_inset(line, &lane, &model.lanes.rows()[line.index], cx)).max(0.0);
    let icon = if lane.sub_icon.is_some() { st.sub_icon_size + st.pair_gap } else { 0.0 };
    let title = said(lane.name, facts::NAME);
    let detail = said(sub, facts::DETAIL);
    let name_font = scene_style::TypeRole::BodyStrong;
    let name = cx.ty(name_font);
    let small = cx.ty(st.sub_font);
    let pair_w = lane.pair.map_or(0.0, |pair| {
        let flag = if lane.pair_flag.is_some() { st.flag_w + st.media_gap } else { 0.0 };
        st.pair_gap + cx.text.width("\u{2013}", &small) + st.pair_gap + flag + cx.text.width(&said(pair, facts::NAME).drawn, &name)
    });
    let name_w = cx.text.width(&title.drawn, &name) + pair_w;
    let detail_w = cx.text.width(&detail.drawn, &small);
    if geo.inline && name_w + st.media_gap + icon + detail_w <= room {
        line.inline = true;
        line.height = st.lane_height_compact;
        return;
    }
    let more = |w: f32, room: f32, text: &str, font| {
        if w <= room { 0 } else { cx.wrap(text, font, room.max(0.0)).len().saturating_sub(1) }
    };
    let titles = more(name_w, room, &title.drawn, name_font);
    let details = more(detail_w, room - icon, &detail.drawn, st.sub_font);
    line.height += titles as f32 * name.line_height + details as f32 * small.line_height;
}

struct Prior<'a> {
    model: &'a TimelineModel,
    layout: TimelineLayout,
}

pub fn layout(model: &TimelineModel, next: Option<&TimelineModel>, state: &TimelineState, body: Rect, cx: &Ctx<'_>, mut previous: Option<Previous<'_, Timeline>>) -> TimelineLayout {
    let next = next.filter(|n| facts::tweens(model, n));
    let compact = compact(model, body, cx);
    let series = series_of(model, cx.tokens);
    let alike = alike_of(model, &series, cx);
    let entries = legend_entries(model, &series, &alike, cx);
    let key_at = if entries.is_empty() { LegendAt::Top } else { model.spec.0.placed.shown(widget_core::paint::wide(body, cx)) };
    let fold_w = if key_at == LegendAt::Side { cx.styles.legend.side_width.min(body.width().max(0.0)) } else { body.width().max(0.0) };
    let entries = widget_core::paint::legend_fit(entries, fold_w, widget_core::paint::Fold { lines: widget_core::paint::legend_lines(key_at, body.height(), cx), open: state.legend_open }, None, key_at, cx);
    let index = match previous.as_mut() {
        Some(p) => std::mem::take(&mut p.layout.index).follow(p.model, model),
        None => Index::build(model),
    };
    let laid = |every: bool| {
        let (mut lines, vis, any_outcome, places) = self::lines(model, state, (compact, every), cx);
        let desired = (desired_label_width(model, &lines, &index, compact, cx), desired_outcome_width(model, &lines, compact, cx));
        let geo = geometry_for(body, compact, any_outcome, (&entries, model.spec.0.placed), desired, cx);
        let mut extent = 0.0;
        for line in &mut lines {
            line.top = extent;
            let row = &model.lanes.rows()[line.index];
            let group = kind_of(row) == Some(Kind::Group);
            let spans = line.heading || group && index.runs(&row.key).is_empty();
            if group && !geo.compact {
                let right = if spans { geo.plot.1 } else { geo.label.1 };
                fit_group(line, model, right - geo.label.0, &geo, cx);
            }
            if geo.stacked && !spans {
                line.height += cx.styles.timeline.heading_height;
            }
            extent += line.height;
        }
        (lines, vis, extent, places, geo)
    };
    let opened = state.expanded.then(|| laid(true)).filter(|(_, _, extent, _, geo)| *extent <= geo.viewport);
    let every = opened.is_some();
    let (mut lines, vis, extent, places, geo) = opened.unwrap_or_else(|| laid(false));
    let geo = geo.opening(&lines, body, cx);
    let frame = &cx.styles.frame;
    let tall = geo.rows_top - body.y0 + extent + cx.styles.timeline.axis_height + (body.y1 - geo.axis.y1);
    let label = geo.label.1 - geo.label.0;
    let outcome = geo.outcome.map_or(0.0, |(x0, x1)| x1 - x0 + cx.styles.timeline.outcome_gap);
    let width = if geo.stacked { label.max(frame.named_time_plot_least) } else { label + cx.styles.timeline.plot_gap + label.max(frame.named_time_plot_least) + outcome };
    let natural = widget_core::natural::Natural::size(width.ceil(), tall).stretching(true);
    let extent = {
        let mut tops: Vec<(f32, f32)> = lines.iter().map(|l| (l.top, l.height)).collect();
        let (extent, _) = widget_core::list::stack(&mut tops, extent, geo.viewport, frame.row_tighten);
        for (line, (top, height)) in lines.iter_mut().zip(tops) {
            (line.top, line.height) = (top, height);
        }
        extent
    };
    let (named, alone, paired) = names_beside_flags(model, &lines, &geo, cx);
    let geo = Geometry { names: (named, paired), alone, ..geo.fitted(extent, cx) };
    let mut prior = previous.filter(|p| p.body == body && p.layout.geo == geo && p.layout.series == series && p.layout.alike == alike && p.model.spec.0.hidden == model.spec.0.hidden).map(|p| Prior { model: p.model, layout: p.layout });
    let room = Room { width: geo.plot.1 - geo.plot.0, pad: cx.styles.timeline.event_size };
    let window = shown(model, state.zoom.as_ref(), room);
    let next_window = next.map(|n| shown(n, state.zoom.as_ref(), room));
    let scale = Scale::of(window, geo.plot.1 - geo.plot.0);
    let origin = crate::window::origin(window);
    let (scroll, whole) = {
        let track = widget_core::Track::new(extent, geo.viewport, |y| widget_core::list::band_of(lines.len(), |i| lines[i].top, extent, y));
        let scroll = track.clamp(state.list.scroll.at());
        (scroll, track.window(scroll))
    };
    let first = lines.partition_point(|l| l.top + l.height <= scroll);
    let last = first + lines[first..].partition_point(|l| l.top < scroll + whole);
    let last = if last > first && last < lines.len() && lines[last - 1].heading { last - 1 } else { last };
    let mut kept: HashMap<RowKey, Placed> = prior.as_mut().map(|p| std::mem::take(&mut p.layout.placed).into_iter().map(|x| (x.key.clone(), x)).collect()).unwrap_or_default();
    let mut placed = Vec::with_capacity(last - first);
    let ctx = Context { model, next, state, geo: &geo, window, next_window, scale, origin, index: &index, places, series: &series, alike: &alike, cx };
    for line in &lines[first..last] {
        let key = &model.lanes.rows()[line.index].key;
        let before = kept.remove(key);
        placed.push(place(&ctx, line, prior.as_ref(), before));
    }
    let chip = date_chip(&ctx, prior.as_ref().and_then(|p| p.layout.chip.as_ref()));
    let sliding = state.zoom.is_none() && matches!(model.spec.0.scope, crate::model::Scope::Trailing(_));
    let same_view = prior.as_ref().is_some_and(|p| p.layout.window == window && p.layout.scale == scale && p.layout.sliding == sliding && p.layout.extent == extent && p.layout.scroll == scroll && p.layout.chip.as_ref().map(|c| c.rect) == chip.as_ref().map(|c| c.rect));
    let before = prior.map(|p| (p.layout.axis, p.layout.gaps, p.layout.legend, p.layout.playhead, p.layout.empty, p.layout.focus));
    let (axis_b, gaps_b, legend_b, playhead_b, empty_b, focus_b) = match before {
        Some((a, g, l, p, e, f)) => (Some(a), Some(g), l, Some(p), e, Some(f)),
        None => (None, None, None, None, None, None),
    };
    let axis_step = scale.map(|s| (s.bucket, crate::axis::step_for(window, geo.plot, geo.compact, cx)));
    let axis = match axis_b {
        Some(a) if same_view => a,
        a => Decor::keep(axis_marks(&ctx, axis_step.map_or(widget_core::date_axis::Step::new(widget_core::date_axis::Unit::Month, 1), |(_, k)| k), sliding, chip.as_ref().map(|c| c.clearance(cx))), a),
    };
    let gaps = Decor::keep(gap_marks(&ctx, whole, scroll, &placed), gaps_b);
    let playhead = Decor::keep(playhead_marks(&ctx, chip.as_ref(), &placed, scroll), playhead_b);
    let legend = geo.legend.map(|r| {
        match legend_b {
            Some((pr, pe, s)) if pr == r && pe == entries => (pr, pe, s),
            _ => (r, entries, Stamp::fresh()),
        }
    });
    let empty = lines.is_empty().then(|| Decor::keep(empty_marks(), empty_b));
    let focus = Decor::keep(focus_marks(&ctx, &lines, &vis, whole, scroll), focus_b);
    let legend_stops = legend.as_ref().map(|(r, e, _)| widget_core::legend_toggle::stops(e, &widget_core::paint::legend_places(e, *r, None, geo.placed, cx), |id| TimelineTarget::Legend(RowKey(id)))).unwrap_or_default();
    TimelineLayout { legend_stops, body, every, hour: model.hour, origin, room, window, next_window, next_hour: next.map(|n| n.hour), scale, axis_step, sliding, lines, vis, extent, scroll, whole, placed, index, axis, gaps, legend, playhead, chip, focus, empty, geo, natural, series, alike }
}

struct Context<'a, 'c> {
    model: &'a TimelineModel,
    next: Option<&'a TimelineModel>,
    state: &'a TimelineState,
    geo: &'a Geometry,
    window: Span,
    next_window: Option<Span>,
    scale: Option<Scale>,
    origin: i32,
    index: &'a Index,
    places: u32,
    series: &'a Dealt<u8>,
    alike: &'a [Paint],
    cx: &'a Ctx<'c>,
}

impl Context<'_, '_> {
    fn data(&self, hour: i32) -> f32 {
        (i64::from(hour) - i64::from(self.origin)) as f32
    }
}

pub(crate) fn place_said(place: u32, count: u32) -> String {
    format!("{place} of {count}")
}

pub fn list_key() -> Key {
    Key::of(("timeline", "list"))
}

pub(crate) fn lane_node(key: &RowKey) -> Key {
    Key::of(("timeline", "lane node", key.as_str()))
}

fn flags(c: &Context<'_, '_>, key: &RowKey) -> (bool, bool) {
    let l = &c.state.list;
    (l.hover.as_ref().is_some_and(|t| t.lane() == key), l.keyboard && l.focus.as_ref().is_some_and(|t| matches!(t, TimelineTarget::Lane(k) if k == key)))
}

fn place(c: &Context<'_, '_>, line: &Line, prior: Option<&Prior<'_>>, before: Option<Placed>) -> Placed {
    let t = &c.model.lanes;
    let row = &t.rows()[line.index];
    let key = row.key.clone();
    let (hovered, focused) = flags(c, &key);
    let fl = (hovered, focused, line.open);
    let mut lane = facts::lane(t, line.index);
    let spans_plot = lane.kind == Kind::Heading || (lane.kind == Kind::Group && c.index.runs(&key).is_empty());
    let lane_row = prior.and_then(|p| p.model.lanes.position(&key).map(|j| (p, j)));
    let run_offset = if c.geo.stacked && !spans_plot { (line.height - c.cx.styles.timeline.heading_height).max(0.0) } else { 0.0 };
    let head_kept = !c.geo.stacked && match (&before, lane_row) {
        (Some(b), Some((p, j))) => {
            let context = b.flags == fl && b.height == line.height && b.index == line.index && b.depth == line.depth && b.place == (line.place, c.places) && b.spans_plot == spans_plot && (b.top > 0.0) == (line.top > 0.0);
            row_stamp((t, line.index), Some(((&p.model.lanes, j), b.head_stamp)), None, context) == b.head_stamp
        }
        _ => false,
    };
    let lane_same = lane_row.is_some_and(|(p, j)| unchanged(Some((t, line.index)), Some((&p.model.lanes, j)), None));
    let mut p = Placed {
        index: line.index,
        key: key.clone(),
        top: line.top,
        height: line.height,
        kind: lane.kind,
        depth: line.depth,
        place: (line.place, c.places),
        spans_plot: spans_plot || c.geo.stacked,
        run_offset,
        flags: fl,
        head: Vec::new(),
        head_stamp: Stamp::fresh(),
        lit: None,
        unshown: Vec::new(),
        spoken: (String::new(), String::new(), String::new()),
        runs: Vec::new(),
        runs_stamp: Stamp::fresh(),
        runs_basis: Basis { bucket: 0, step: 0, origin: 0, height: 0.0, kind: lane.kind, fits: Vec::new(), inside: Vec::new(), arts: Vec::new(), blanks: Vec::new(), gaps: Vec::new() },
        live: Vec::new(),
        live_stamp: Stamp::fresh(),
        edges: Vec::new(),
        edge_stamp: Stamp::fresh(),
        edge_at: None,
        arts: Vec::new(),
        points: Vec::new(),
        cache: Vec::new(),
        live_basis: None,
    };
    let head = if run_offset > 0.0 { Line { height: run_offset, ..*line } } else { *line };
    p.lit = fl.0.then(|| lane_band(c, &head, &lane));
    let mut before = before;
    match before.as_mut().filter(|_| head_kept) {
        Some(b) => {
            p.head = std::mem::take(&mut b.head);
            p.head_stamp = b.head_stamp;
            p.unshown = std::mem::take(&mut b.unshown);
            p.spoken = std::mem::take(&mut b.spoken);
        }
        None => {
            let (marks, unshown, spoken) = head_marks(c, &head, lane.clone(), fl);
            p.head = marks;
            p.unshown = unshown;
            p.spoken = spoken;
        }
    }
    lane.unshown = p.unshown.clone();
    if lane.kind != Kind::Heading {
        let plot = Line { height: line.height - run_offset, ..*line };
        place_runs(c, &plot, &lane, prior.filter(|_| lane_same), before, &mut p);
    }
    p
}

#[expect(clippy::too_many_arguments, reason = "a lane's words are placed in one span, beside a flag or not")]
fn words(marks: &mut Vec<Mark>, (x, width, mid): (f32, f32, f32), t: &TextValue, label: &str, font: scene_style::TypeRole, ink: Color, (flag, set): (bool, FlagSet), c: &Context<'_, '_>) -> (f32, Shown) {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let f = said(t, label);
    let shown = Shown::of(f.look);
    if f.look.is_missing() {
        let slot = Rect::new(x, mid - st.bar_height, x + width.max(0.0), mid + st.bar_height);
        let stub = missing_stub(slot, &f, false, cx);
        if let Some((wx, text, _)) = stub.words {
            let y = baseline(slot.y0, slot.height(), &text);
            marks.push(Mark::Text { origin: Tween::from(Point::new(wx.round(), y)), text, ink: cx.ink(st.sub_ink) });
        }
        return (stub.extent.x1, shown);
    }
    let drawn = whole_parts(&f.drawn, |text| cx.text.width(text, &cx.ty(font)) <= width);
    let Some(text) = cx.fit_beside(drawn, font, width.max(0.0), flag, set) else { return (x, shown) };
    let end = x + text.width;
    let y = baseline(mid - st.bar_height, st.bar_height + st.bar_height, &text);
    marks.push(Mark::Text { origin: Tween::from(Point::new(x.round(), y)), text, ink });
    (end, shown)
}

const PARTS: &str = " \u{b7} ";

fn whole_parts(text: &str, fits: impl Fn(&str) -> bool) -> &str {
    let shorter = std::iter::successors(Some(text), |shown| shown.rsplit_once(PARTS).map(|(head, _)| head));
    shorter.into_iter().find(|shown| fits(shown)).unwrap_or(text)
}

fn stacked_text(marks: &mut Vec<Mark>, x: f32, (first_mid, line): (f32, f32), lines: Vec<ShapedText>, ink: Color, bar: f32) {
    for (i, text) in lines.into_iter().enumerate() {
        let mid = first_mid + line * i as f32;
        let y = baseline(mid - bar, bar + bar, &text);
        marks.push(Mark::Text { origin: Tween::from(Point::new(x.round(), y)), text, ink });
    }
}

fn alone(marks: &mut [Mark], at: Option<usize>) {
    if let Some(Mark::Art { alone, .. }) = at.and_then(|at| marks.get_mut(at)) {
        *alone = true;
    }
}

fn run_caption(c: &Context<'_, '_>, lane: &LaneFacts<'_>, marks: &mut Vec<Mark>, x: f32, right: f32, mid: f32) {
    let list = &c.state.list;
    let selected = list.hover.iter().chain(list.focus.iter().filter(|_| list.keyboard)).find_map(|t| match t {
        TimelineTarget::Run(k, run) if k == lane.key => Some(run),
        _ => None,
    });
    let runs = c.index.runs(lane.key);
    let current = runs.iter().filter_map(|k| c.model.runs.row(k).and_then(|r| facts::run(c.model, r)))
        .filter(|r| r.start < c.window.end && r.end.is_none_or(|end| end >= c.window.start) && !hidden_paint(c.model, r.paint))
        .filter(|r| r.label.is_some() && (Some(r.key) == selected || r.tone != Some(Tone::Outline)))
        .max_by_key(|r| (Some(r.key) == selected, r.start));
    let Some(run) = current else { return };
    let Some(label) = run.label.filter(|s| *s != lane.name) else { return };
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let name = said(label, facts::NAME);
    let date = cx.shape(&widget_core::date::format_day(run.start), st.sub_font, None);
    let mut end = right;
    if run.since == Since::Seen && date.width + st.media_gap + cx.text.width(&name.drawn, &cx.ty(st.sub_font)) <= right - x {
        let y = baseline(mid - st.bar_height, st.bar_height + st.bar_height, &date);
        end -= date.width;
        marks.push(Mark::Text { origin: Tween::from(Point::new(end.round(), y)), text: date, ink: cx.ink(st.sub_ink) });
        end -= st.media_gap;
    }
    if end > x {
        words(marks, (x, end - x, mid), label, facts::NAME, st.sub_font, cx.ink(st.sub_ink), (false, FlagSet::Named), c);
    }
}

fn lane_reach(c: &Context<'_, '_>, lane: &LaneFacts<'_>) -> (f32, f32, bool) {
    let geo = c.geo;
    let x1 = geo.plot.1.max(geo.outcome.map_or(geo.plot.1, |o| o.1));
    let spans_plot = lane.kind == Kind::Heading || (lane.kind == Kind::Group && c.index.runs(lane.key).is_empty());
    (geo.label.0, x1, spans_plot)
}

fn lane_band(c: &Context<'_, '_>, line: &Line, lane: &LaneFacts<'_>) -> Rect {
    let (x0, x1, spans_plot) = lane_reach(c, lane);
    let stacked = c.geo.stacked && !spans_plot;
    Rect::new(x0, 0.0, x1, line.height + if stacked { c.cx.styles.timeline.heading_height } else { 0.0 })
}

fn head_marks(c: &Context<'_, '_>, line: &Line, mut lane: LaneFacts<'_>, fl: (bool, bool, Option<bool>)) -> (Vec<Mark>, Vec<Arc<str>>, (String, String, String)) {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let geo = c.geo;
    let h = line.height;
    let mid = f32::midpoint(0.0, h);
    let subject: Arc<str> = Arc::from(lane.key.as_str());
    let shows = |marks: &mut Vec<Mark>, fact: &str, shown: Shown| marks.push(Mark::Shown { subject: subject.clone(), fact: fact.to_owned(), shown });
    let mut m = Vec::new();
    let (hovered, focused, open) = fl;
    let (x0, x1, spans_plot) = lane_reach(c, &lane);
    let right = if spans_plot { geo.outcome.map_or(x1, |o| o.0 - st.outcome_gap) } else { geo.label.1 };
    let stacked = geo.stacked && !spans_plot;
    let band = lane_band(c, line, &lane);
    if lane.kind == Kind::Group {
        m.push(Mark::Rect { rect: Tween::from(band), radius: st.icon_radius, ink: faded(cx.ink(st.group_divider), st.lighter_opacity) });
    }
    let cue_space = cue_width(&c.model.lanes.rows()[line.index], cx);
    if (hovered || focused) && cue_space > 0.0 {
        let (cue, ink) = widget_core::paint::drill_cue(cx);
        m.push(Mark::Text { origin: Tween::from(Point::new((right - cue.width).round(), widget_core::ctx::baseline(0.0, h, &cue))), text: cue, ink });
    }
    let right = if hovered || focused || lane.kind == Kind::Group { right - cue_space } else { right };
    let hair = cx.hairline();
    if lane.kind == Kind::Group && line.top > 0.0 {
        m.push(Mark::Rect { rect: Tween::from(Rect::new(x0, 0.0, x1, hair)), radius: 0.0, ink: cx.ink(st.group_divider) });
    }
    if focused {
        m.push(Mark::Ring { rect: band });
    }
    let mut x = geo.label.0 + indent(line, &lane, cx);
    let mut toggle = None;
    if let Some(is_open) = open {
        let cxm = (x + f32::midpoint(0.0, st.chevron_width)).round();
        let mid = mid.round();
        let s = st.chevron_size;
        let ink = cx.ink(st.chevron_mark);
        let (a, b, tip) = if is_open {
            (Point::new(cxm - s, mid - f32::midpoint(0.0, s)), Point::new(cxm + s, mid - f32::midpoint(0.0, s)), Point::new(cxm, mid + f32::midpoint(0.0, s)))
        } else {
            (Point::new(cxm - f32::midpoint(0.0, s), mid - s), Point::new(cxm - f32::midpoint(0.0, s), mid + s), Point::new(cxm + f32::midpoint(0.0, s), mid))
        };
        m.push(Mark::Line { ends: Tween::from((a, tip)), width: st.chevron_stroke, ink });
        m.push(Mark::Line { ends: Tween::from((b, tip)), width: st.chevron_stroke, ink });
        x += st.chevron_width + st.chevron_gap;
        toggle = Some(Rect::new(geo.label.0, 0.0, x, h));
    }
    let picture = |m: &mut Vec<Mark>, x: &mut f32, art: &widget_core::Art, size: (f32, f32), radius: f32, fact: &str, unshown_names: &mut Vec<Arc<str>>| {
        if *x + size.0 > right {
            return;
        }
        let r = Rect::from_size(*x, (mid - f32::midpoint(size.1, 0.0)).round(), size.0, size.1);
        m.push(Mark::Art { rect: r, art: art.clone(), radius, alone: false });
        if let Some(name) = unshown(art, cx) {
            unshown_names.push(name);
            m.push(Mark::Shown { subject: subject.clone(), fact: fact.to_owned(), shown: Shown::Missing });
        }
        *x += size.0 + st.media_gap;
    };
    let mut names = Vec::new();
    let media_x = x;
    let flag_at = lane.flag.is_some().then_some(m.len());
    if let Some(a) = lane.flag {
        picture(&mut m, &mut x, a, (st.flag_w, st.flag_h), widget_core::art::flag_radius(c.cx), "art", &mut names);
    } else if let Some(a) = lane.icon.filter(|_| c.model.spec.0.plated) {
        let at = m.len();
        picture(&mut m, &mut x, a, (st.icon_size, st.icon_size), 0.0, "art", &mut names);
        if let Some(Mark::Art { rect, art, .. }) = m.get(at).cloned() {
            m[at] = Mark::Plated { rect, art };
        }
    } else if let Some(a) = lane.icon {
        picture(&mut m, &mut x, a, (st.icon_size, st.icon_size), st.icon_radius, "art", &mut names);
    } else if let Some(p) = lane.swatch {
        let r = Rect::from_size(x, (mid - f32::midpoint(st.swatch_size, 0.0)).round(), st.swatch_size, st.swatch_size);
        m.push(Mark::Rect { rect: Tween::from(r), radius: st.swatch_radius, ink: ink_of(drawn(c.series, Some(p)), cx) });
        x += st.swatch_size + st.media_gap;
    }
    let heading = lane.kind == Kind::Heading;
    let outcome_said = lane.outcome.filter(|_| geo.outcome.is_some());
    let sub = lane.sub.filter(|s| outcome_said.is_none_or(|o| o != *s));
    let two = !heading && !line.inline && sub.is_some() && h > st.lane_height_compact;
    let (font, ink) = match lane.kind {
        Kind::Heading => (st.heading_font, cx.ink(st.heading_ink)),
        Kind::Group => (scene_style::TypeRole::BodyStrong, cx.ink(st.name_ink)),
        _ => (st.name_font, cx.ink(st.name_ink)),
    };
    let sub_said = sub.filter(|_| two).map(|s| said(s, facts::DETAIL)).filter(|f| !f.look.is_missing());
    let compact_group = lane.kind == Kind::Group && lane.flag.is_some() && sub_said.as_ref().is_some_and(|s| cx.text.width(&s.drawn, &cx.ty(st.sub_font)) > right - x);
    let sub_start = if compact_group { media_x } else { x };
    let sub_x = sub_start + if lane.sub_icon.is_some() && sub_start + st.sub_icon_size <= right { st.sub_icon_size + st.pair_gap } else { 0.0 };
    let (name_line, sub_line) = (cx.ty(font).line_height, cx.ty(st.sub_font).line_height);
    let titled = lane.kind == Kind::Group;
    let room = (right - x).max(0.0);
    let wrapped = if titled && two && !geo.compact && lane.pair.is_none() && let Some(name) = lane.name.text() && cx.text.width(name.as_str(), &cx.ty(font)) > room {
        cx.wrap(name.as_str(), font, room)
    } else {
        Vec::new()
    };
    let title_height = name_line * wrapped.len().max(1) as f32;
    let sub_lines = sub_said.as_ref().map(|f| cx.wrap_within(&f.drawn, st.sub_font, (right - sub_x).max(0.0), ((h - title_height) / sub_line).floor() as usize)).unwrap_or_default();
    let member = line.depth > 0 && lane.pair.is_none() && cx.names && lane.flag.is_some_and(widget_core::Art::is_flag);
    let set = if member { FlagSet::Named } else if c.geo.alone.binary_search(&line.index).is_ok() { FlagSet::Bare } else { c.geo.names.0 };
    let unnamed = !titled && lane.flag.is_some_and(widget_core::Art::is_flag) && !set.named();
    let name_line = if unnamed { 0.0 } else { name_line };
    let (name_mid, sub_mid) = if !wrapped.is_empty() || sub_lines.len() > 1 {
        let title = if unnamed { 0.0 } else { title_height };
        let top = f32::midpoint(h, -(title + sub_line * sub_lines.len().max(1) as f32));
        (top + f32::midpoint(name_line, 0.0), top + title + f32::midpoint(sub_line, 0.0))
    } else if two && !unnamed {
        (mid - st.name_rise, mid + st.sub_drop)
    } else {
        (mid, mid)
    };
    if (compact_group || !wrapped.is_empty()) && let Some(Mark::Art { rect, .. }) = flag_at.and_then(|i| m.get_mut(i)) {
        *rect = Rect::from_size(rect.x0, (name_mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
    }
    let sep_font = cx.ty(st.sub_font);
    let sep_w = cx.text.width("\u{2013}", &sep_font);
    let flag2 = if lane.pair_flag.is_some() { st.flag_w + st.media_gap } else { 0.0 };
    let fixed = st.pair_gap + sep_w + st.pair_gap + flag2;
    let (name_room, pair_named) = match lane.pair {
        Some(p) => {
            let pf = said(p, facts::NAME);
            let a = cx.text.width(&said(lane.name, facts::NAME).drawn, &cx.ty(font));
            let b = cx.text.width(&pf.drawn, &cx.ty(font));
            if pf.look != Look::Figure {
                (f32::midpoint(0.0, room), true)
            } else {
                (pair_rooms(room, a, fixed, b).0, true)
            }
        }
        None => (room, false),
    };
    let (end, shown) = if !wrapped.is_empty() {
        stacked_text(&mut m, x, (name_mid, name_line), wrapped, ink, st.bar_height);
        (right, facts::shown_of(lane.name))
    } else if member && let Some(name) = lane.name.text() {
        let text = cx.fit_label(name.as_str(), font, name_room);
        let y = baseline(name_mid - st.bar_height, st.bar_height + st.bar_height, &text);
        let end = x + text.width;
        m.push(Mark::Text { origin: Tween::from(Point::new(x.round(), y)), text, ink });
        (end, Shown::of(said(lane.name, facts::NAME).look))
    } else {
        words(&mut m, (x, name_room, name_mid), lane.name, facts::NAME, font, ink, (!titled && lane.flag.is_some_and(widget_core::Art::is_flag), set), c)
    };
    shows(&mut m, "name", shown);
    if end <= x {
        alone(&mut m, flag_at);
    }
    let mut line_end = end;
    if let Some(p) = lane.pair {
        let sep = cx.shape("\u{2013}", st.sub_font, None);
        let sx = end + st.pair_gap;
        if sx + sep.width < right {
            let y = baseline(name_mid - st.bar_height, st.bar_height + st.bar_height, &sep);
            let w = sep.width;
            m.push(Mark::Text { origin: Tween::from(Point::new(sx.round(), y)), text: sep, ink: cx.ink(st.sub_ink) });
            let mut px = sx + w + st.pair_gap;
            let pair_at = lane.pair_flag.map(|a| {
                let at = m.len();
                picture(&mut m, &mut px, a, (st.flag_w, st.flag_h), widget_core::art::flag_radius(c.cx), "pair art", &mut names);
                if let Some(Mark::Art { rect, .. }) = m.get_mut(at) {
                    *rect = Rect::from_size(rect.x0, (name_mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
                }
                at
            });
            let pair_end = if pair_named {
                let (end, shown) = words(&mut m, (px, (right - px).max(0.0), name_mid), p, facts::NAME, font, ink, (lane.pair_flag.is_some_and(widget_core::Art::is_flag), c.geo.names.1), c);
                shows(&mut m, "pair", shown);
                end
            } else {
                px
            };
            if pair_end <= px {
                alone(&mut m, pair_at);
            }
            line_end = pair_end;
        }
    }
    if stacked && !two && lane.kind == Kind::Lane && lane.flag.is_none() && lane.icon.is_none() {
        run_caption(c, &lane, &mut m, line_end + st.media_gap, right, mid);
    }
    if line.inline && let Some(s) = sub {
        let mut sx = line_end + st.media_gap;
        if let Some(a) = lane.sub_icon {
            let size = st.sub_icon_size;
            if sx + size <= right {
                m.push(Mark::Art { rect: Rect::from_size(sx, (name_mid - f32::midpoint(size, 0.0)).round(), size, size), art: a.clone(), radius: 0.0, alone: false });
                if let Some(name) = unshown(a, cx) {
                    names.push(name);
                    m.push(Mark::Shown { subject: subject.clone(), fact: "sub art".to_owned(), shown: Shown::Missing });
                }
                sx += size + st.pair_gap;
            }
        }
        let (_, shown) = words(&mut m, (sx, (right - sx).max(0.0), name_mid), s, facts::DETAIL, st.sub_font, cx.ink(st.sub_ink), (false, FlagSet::Named), c);
        shows(&mut m, "sub", shown);
    }
    if two && let Some(s) = sub {
        let mut sx = sub_start;
        if let Some(a) = lane.sub_icon {
            let size = st.sub_icon_size;
            if sx + size <= right {
                m.push(Mark::Art { rect: Rect::from_size(sx, (sub_mid - f32::midpoint(size, 0.0)).round(), size, size), art: a.clone(), radius: 0.0, alone: false });
                if let Some(name) = unshown(a, cx) {
                    names.push(name);
                    m.push(Mark::Shown { subject: subject.clone(), fact: "sub art".to_owned(), shown: Shown::Missing });
                }
                sx += size + st.pair_gap;
            }
        }
        if sub_lines.is_empty() {
            let (_, shown) = words(&mut m, (sx, (right - sx).max(0.0), sub_mid), s, facts::DETAIL, st.sub_font, cx.ink(st.sub_ink), (false, FlagSet::Named), c);
            shows(&mut m, "sub", shown);
        } else {
            stacked_text(&mut m, sx, (sub_mid, sub_line), sub_lines, cx.ink(st.sub_ink), st.bar_height);
            shows(&mut m, "sub", Shown::of(said(s, facts::DETAIL).look));
        }
    }
    if let (Some(o), Some(t)) = (geo.outcome, lane.outcome) {
        let f = said(t, facts::OUTCOME);
        let line = cx.ty(st.outcome_font).line_height;
        let lines = if f.look.is_missing() { Vec::new() } else { cx.wrap_within(&f.drawn, st.outcome_font, o.1 - o.0, (h / line).floor() as usize) };
        if lines.is_empty() {
            let (_, shown) = words(&mut m, (o.0, o.1 - o.0, mid), t, facts::OUTCOME, st.outcome_font, cx.ink(st.outcome_ink), (false, FlagSet::Named), c);
            shows(&mut m, "outcome", shown);
        } else {
            let first = mid - f32::midpoint(line * (lines.len() - 1) as f32, 0.0);
            stacked_text(&mut m, o.0, (first, line), lines, cx.ink(st.outcome_ink), st.bar_height);
            shows(&mut m, "outcome", Shown::of(f.look));
        }
    }
    lane.unshown = names.clone();
    let speech = lane.speech(open);
    let printed = lane.sub.map(|s| said(s, facts::DETAIL).drawn).unwrap_or_default();
    let node = lane_node(lane.key);
    if heading {
        m.push(Mark::Node { key: node, role: Role::Label, rect: band, name: speech.clone(), value: None, parent: list_key() });
    } else {
        m.push(Mark::Area { target: TimelineTarget::Lane(lane.key.clone()), rect: band });
        if let Some(r) = toggle {
            m.push(Mark::Area { target: TimelineTarget::Toggle(lane.key.clone()), rect: r });
        }
        let placed = format!("{speech}, {}", place_said(line.place, c.places));
        m.push(Mark::Node { key: node, role: Role::ListItem, rect: band, name: lane.title(), value: Some((printed.clone(), placed)), parent: list_key() });
    }
    (m, names, (lane.title(), printed, speech))
}

struct Item<'a> {
    facts: Vec<RunFacts<'a>>,
    caches: Vec<usize>,
    start: i32,
    end: i32,
    open: bool,
    shape: Shape,
}

fn interchangeable(a: &RunFacts<'_>, b: &RunFacts<'_>) -> bool {
    a.shape == Shape::Bar && b.shape == Shape::Bar && a.label == b.label && a.paint == b.paint && a.until == Until::Seen && b.since != Since::By
}

fn place_runs(c: &Context<'_, '_>, line: &Line, lane: &LaneFacts<'_>, prior: Option<&Prior<'_>>, before: Option<Placed>, p: &mut Placed) {
    let cx = c.cx;
    let m = c.model;
    let keys = c.index.runs(lane.key);
    let mut rows: Vec<(usize, &widget_core::model::Row)> = keys.iter().filter_map(|k| m.runs.position(k).and_then(|i| m.runs.row_at(i).map(|r| (i, r)))).filter(|(_, r)| lane_of(r) == Some(lane.key)).collect();
    if !rows.is_sorted_by_key(|(i, _)| *i) {
        rows.sort_by_key(|(i, _)| *i);
    }
    let stable = prior.is_some_and(|pr| pr.model.spec.0.gaps == m.spec.0.gaps && (pr.model.hour == m.hour || m.spec.0.gaps.iter().all(|g| g.last.is_some())));
    let mut before = before;
    let mut old: Vec<Option<RunCache>> = before.as_mut().map(|b| std::mem::take(&mut b.cache).into_iter().map(Some).collect()).unwrap_or_default();
    let old_keys: Vec<RowKey> = old.iter().flatten().map(|rc| rc.key.clone()).collect();
    let mut caches = Vec::with_capacity(rows.len());
    let mut all_kept = before.is_some();
    let mut facts_list = Vec::with_capacity(rows.len());
    let titles: Vec<String> = [Some(lane.title()), Some(said(lane.name, facts::NAME).drawn), lane.parent.and_then(|p| m.lanes.position(p)).map(|i| said(facts::lane(&m.lanes, i).name, facts::NAME).drawn)].into_iter().flatten().collect();
    let repeats_title = |label: &widget_core::Formatted| titles.contains(&label.drawn);
    for (n, &(i, row)) in rows.iter().enumerate() {
        let Some(f) = facts::run(m, row) else { continue };
        let at_n = old.get(n).and_then(Option::as_ref).is_some_and(|rc| rc.key == row.key);
        let slot = if at_n { Some(n) } else { old.iter().position(|o| o.as_ref().is_some_and(|rc| rc.key == row.key)) };
        let reused = slot.filter(|_| stable).and_then(|s| {
            let pr = prior?;
            let j = pr.model.runs.position(&row.key)?;
            if !logged_unchanged((&m.runs, i), (&pr.model.runs, j)) {
                return None;
            }
            old[s].take().map(|rc| RunCache { at: i, ..rc })
        });
        let cache = match reused {
            Some(rc) => rc,
            None => {
                all_kept = false;
                let label = f.label_said().filter(|l| !repeats_title(l)).map(|l| (cx.shape(&l.drawn, cx.styles.timeline.run_label, None), l.look));
                RunCache { key: row.key.clone(), at: i, label, speech: f.speech(&lane.title()), shown: f.shown() }
            }
        };
        caches.push(cache);
        facts_list.push(f);
    }
    let Some(scale) = c.scale else {
        p.cache = caches;
        return;
    };
    let items = items(m, &facts_list, scale, m_end(c));
    let (done, live): (Vec<&Item<'_>>, Vec<&Item<'_>>) = items.iter().partition(|it| !it.open);
    let mut reach = i32::MIN;
    let mut before_end = Vec::with_capacity(items.len());
    for it in &items {
        before_end.push(reach);
        reach = reach.max(it.end);
    }
    let step = inside_step(c);
    let arts: Vec<bool> = items.iter().map(|it| art_fits(c, scale, step, lane.kind, it)).collect();
    let fits: Vec<Place> = items.iter().enumerate().map(|(k, _)| place_of(c, scale, step, lane.kind, &items, k, before_end[k], &caches, arts[k])).collect();
    let inside: Vec<bool> = items.iter().map(|it| inside(c, extent(c, scale, it))).collect();
    let now = m_end(c);
    let (blanks, trailing) = match lane.blank {
        Some(_) => {
            let all = facts::blanks(facts_list.iter().map(|f| (f.start, f.end.map_or(now, |e| e.saturating_add(1)))), &m.spec.0, m.hour);
            let shown: Vec<(i32, i32)> = all.into_iter().filter(|&(a, z)| self::inside(c, (c.data(a), c.data(z)))).collect();
            let trailing = shown.last().copied().filter(|&(_, z)| z >= now);
            (shown.into_iter().filter(|&(_, z)| z < now).collect(), trailing)
        }
        None => (Vec::new(), None),
    };
    let basis = Basis {
        bucket: scale.bucket,
        step,
        origin: c.origin,
        height: line.height,
        kind: lane.kind,
        fits: items.iter().zip(&fits).filter(|(it, _)| !it.open).map(|(_, f)| *f).collect(),
        inside: items.iter().zip(&inside).filter(|(it, _)| !it.open).map(|(_, v)| *v).collect(),
        arts: items.iter().zip(&arts).filter(|(it, _)| !it.open).map(|(_, v)| *v).collect(),
        blanks,
        gaps: facts::gaps_over(&m.spec.0, m.hour, c.window.start, c.window.end).map(|g| (g.first, g.last)).collect(),
    };
    let same_keys = old_keys.len() == caches.len() && old_keys.iter().zip(&caches).all(|(a, b)| *a == b.key);
    let same_runs = before.as_ref().is_some_and(|b| b.runs_basis == basis) && same_keys;
    let blank_area = |(a, z): (i32, i32)| {
        let end = if z == now && now >= c.window.end { i32::MAX } else { z };
        Mark::Area { target: TimelineTarget::Blank(lane.key.clone(), a), rect: Rect::new(c.data(a), 0.0, c.data(end), line.height) }
    };
    let run_marks = |list: &[&Item<'_>], blanks: &[(i32, i32)]| {
        let mut out: Vec<Mark> = blanks.iter().copied().map(blank_area).collect();
        for it in list {
            let k = items.iter().position(|x| std::ptr::eq(x, *it)).unwrap_or(0);
            item_marks(c, scale, line, lane, it, (fits[k], arts[k]), &caches, &mut out);
        }
        out
    };
    let before_runs = before.as_mut().map(|b| (std::mem::take(&mut b.runs), b.runs_stamp));
    match before_runs {
        Some((marks, stamp)) if all_kept && same_runs => {
            p.runs = marks;
            p.runs_stamp = stamp;
        }
        _ => {
            p.runs = run_marks(&done, &basis.blanks);
            p.runs_stamp = Stamp::fresh();
        }
    }
    let live_basis = LiveBasis {
        origin: c.origin,
        hour: m.hour,
        next_hour: c.next.map(|n| n.hour),
        bucket: scale.bucket,
        height: line.height,
        ends: live.iter().map(|it| it.facts.first().map_or((m_end(c), false), |f| (next_end(c, f), continues(c, it)))).collect(),
        fits: items.iter().zip(&fits).filter(|(it, _)| it.open).map(|(_, f)| *f).collect(),
        inside: items.iter().zip(&inside).filter(|(it, _)| it.open).map(|(_, v)| *v).collect(),
        arts: items.iter().zip(&arts).filter(|(it, _)| it.open).map(|(_, v)| *v).collect(),
        blank: trailing.map(|(a, _)| a),
    };
    let reuse = before.as_mut().filter(|b| all_kept && same_keys && b.live_basis.as_ref() == Some(&live_basis) && b.runs_basis.kind == basis.kind);
    if let Some(b) = reuse {
        p.live = std::mem::take(&mut b.live);
        p.live_stamp = b.live_stamp;
        p.edges = std::mem::take(&mut b.edges);
        p.edge_stamp = b.edge_stamp;
        p.edge_at = b.edge_at;
    } else {
        p.live = run_marks(&live, trailing.as_slice());
        p.live_stamp = match &before {
            Some(b) if b.live == p.live => b.live_stamp,
            _ => Stamp::fresh(),
        };
        let edge_tween = |list: &[&Item<'_>]| list.iter().any(|it| it.shape == Shape::Bar && f64::from(it.end - it.start) >= f64::from(cx.styles.timeline.min_run) * scale.grain);
        if edge_tween(&live) && lane.kind != Kind::Group {
            let now = c.data(m.hour.saturating_add(1));
            let then = c.next.filter(|_| c.next_window.is_some()).map_or(now, |n| c.data(n.hour.saturating_add(1)));
            p.edge_at = Some(Tween::new(now, then));
            p.edges = edge_marks(c, line, lane, &live);
        }
        p.edge_stamp = match &before {
            Some(b) if b.edges == p.edges => b.edge_stamp,
            _ => Stamp::fresh(),
        };
    }
    let old_arts = before.as_mut().map(|b| std::mem::take(&mut b.arts)).unwrap_or_default();
    p.arts = items
        .iter()
        .zip(&arts)
        .zip(&inside)
        .filter(|((_, fit), shown)| **fit && **shown)
        .filter_map(|((it, _), _)| run_art(c, line, it))
        .map(|a| match old_arts.iter().find(|o| o.same(&a)) {
            Some(o) => RunArt { stamp: o.stamp, ..a },
            None => a,
        })
        .collect();
    let old_points = before.as_mut().map(|b| std::mem::take(&mut b.points)).unwrap_or_default();
    p.points = items
        .iter()
        .zip(&inside)
        .filter(|(it, shown)| it.shape == Shape::Event && **shown)
        .filter_map(|(it, _)| run_point(c, line, &lane.key, it))
        .collect();
    spread_points(c, &mut p.points);
    p.points = std::mem::take(&mut p.points)
        .into_iter()
        .map(|a| match old_points.iter().find(|o| o.key == a.key && o.at == a.at && o.marks == a.marks) {
            Some(o) => RunPoint { stamp: o.stamp, ..a },
            None => a,
        })
        .collect();
    p.runs_basis = basis;
    p.live_basis = Some(live_basis);
    p.cache = caches;
}

fn icon_size(st: &scene_style::TimelineStyle) -> f32 {
    st.icon_size.min(st.bar_height)
}

fn bar_art(st: &scene_style::TimelineStyle) -> f32 {
    icon_size(st) + st.media_gap
}

fn art_fits(c: &Context<'_, '_>, scale: Scale, step: i32, kind: Kind, it: &Item<'_>) -> bool {
    let st = &c.cx.styles.timeline;
    if kind == Kind::Group || it.shape != Shape::Bar || it.facts.last().and_then(|f| f.icon).is_none() {
        return false;
    }
    let end_now = if it.open { m_end(c) } else { it.end };
    let start = it.start.max(c.window.start);
    let hours = f64::from(end_now - start);
    let most = if it.open { 1.0 / crate::window::hours_px(c.window, c.geo.plot) } else { (f64::from(step.saturating_add(1)) / f64::from(st.inside_step_count)).exp2() };
    let px = (hours / most) as f32;
    let (lead, trail) = gap_edges(c, it);
    let lead = if start == it.start { lead } else { 0.0 };
    f64::from(end_now - it.start) >= f64::from(st.min_run) * scale.grain && px >= st.inside_min && px - lead - trail - st.run_label_gap - bar_art(st) >= 0.0
}

fn run_art(c: &Context<'_, '_>, line: &Line, it: &Item<'_>) -> Option<RunArt> {
    let st = &c.cx.styles.timeline;
    let last = it.facts.last()?;
    let art = last.icon?.clone();
    let start = it.start.max(c.window.start);
    let lead = if start == it.start { gap_edges(c, it).0 } else { 0.0 };
    let mid = f32::midpoint(0.0, line.height);
    let size = icon_size(st);
    let rect = Rect::from_size(lead + st.run_label_gap, (mid - f32::midpoint(size, 0.0)).round(), size, size);
    Some(RunArt { key: Key::of(("timeline", "run art", last.key.as_str())), at: c.data(start), rect, art, stamp: Stamp::fresh() })
}

fn run_point(c: &Context<'_, '_>, line: &Line, lane: &RowKey, it: &Item<'_>) -> Option<RunPoint> {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let first = it.facts.first()?;
    let mid = f32::midpoint(0.0, line.height);
    let half = st.event_size * std::f32::consts::FRAC_1_SQRT_2;
    let (fill, edge) = match drawn(c.series, first.paint) {
        Some(paint) => (ink_of(Some(paint), cx), ink_of(Some(paint), cx)),
        None => (cx.tokens.colour(scene_style::ColourRole::GlassPanel).over(cx.tokens.colour(scene_style::ColourRole::SurfaceCanvas)).into(), cx.ink(st.sub_ink)),
    };
    let marks = vec![Mark::Own(Some(TimelineTarget::Run(lane.clone(), first.key.clone()))), Mark::Diamond { centre: Point::new(0.0, mid), half, fill, edge, stroke: st.mark_stroke }];
    Some(RunPoint { key: Key::of(("timeline", "run point", first.key.as_str())), at: c.data(it.start) + f32::midpoint(0.0, 1.0), marks, stamp: Stamp::fresh() })
}

fn spread_points(c: &Context<'_, '_>, points: &mut [RunPoint]) {
    let st = &c.cx.styles.timeline;
    let half = st.event_size * std::f32::consts::FRAC_1_SQRT_2;
    let spacing = half + half + st.mark_stroke;
    let per = crate::window::hours_px(c.window, c.geo.plot) as f32;
    let xs: Vec<f32> = points.iter().map(|p| p.at * per).collect();
    let mut groups: Vec<(usize, usize, f32)> = Vec::with_capacity(xs.len());
    for (k, &x) in xs.iter().enumerate() {
        let (mut start, mut sum) = (k, x);
        while let Some(&(from, to, mean)) = groups.last() {
            let n = (to - from) as f32;
            let width = |count: usize| spacing * (count - 1) as f32;
            let centre = sum / (k + 1 - start) as f32;
            let right = mean + f32::midpoint(0.0, width(to - from));
            let left = centre - f32::midpoint(0.0, width(k + 1 - start));
            if left - right >= spacing {
                break;
            }
            groups.pop();
            sum += mean * n;
            start = from;
        }
        groups.push((start, k + 1, sum / (k + 1 - start) as f32));
    }
    let mut at: Vec<f32> = xs.clone();
    for (from, to, mean) in groups {
        let left = mean - f32::midpoint(0.0, spacing * (to - from - 1) as f32);
        for (k, x) in at[from..to].iter_mut().enumerate() {
            *x = left + spacing * k as f32;
        }
    }
    let (base, width) = ((i64::from(c.window.start) - i64::from(c.origin)) as f32 * per, c.geo.plot.1 - c.geo.plot.0);
    let (low, high) = (base + half, base + width - half);
    let seen = xs.partition_point(|&x| x < base)..xs.partition_point(|&x| x <= base + width);
    let (start, end) = (seen.start, seen.end);
    let shown = &mut at[seen];
    let gaps = shown.len().saturating_sub(1) as f32;
    let step = if gaps > 0.0 { spacing.min(((width - half - half) / gaps).max(0.0)) } else { spacing };
    if let (Some(&first), Some(&last)) = (shown.first(), shown.last())
        && width >= half + half
        && (first < low || last > high || step < spacing)
    {
        let mut floor = low;
        for x in shown.iter_mut() {
            *x = x.max(floor);
            floor = *x + step;
        }
        let mut ceiling = high;
        for x in shown.iter_mut().rev() {
            *x = x.min(ceiling);
            ceiling = *x - step;
        }
    }
    for k in end.max(1)..at.len() {
        at[k] = at[k].max(at[k - 1] + spacing);
    }
    for k in (0..start.min(at.len().saturating_sub(1))).rev() {
        at[k] = at[k].min(at[k + 1] - spacing);
    }
    for (k, p) in points.iter_mut().enumerate() {
        let to = at[k] - xs[k];
        for mark in &mut p.marks {
            if let Mark::Diamond { centre, half, .. } = mark {
                centre.x = to;
                if k >= start && k < end {
                    *half = half.min(f32::midpoint((step - st.mark_stroke).max(st.mark_stroke), 0.0));
                }
            }
        }
    }
}

fn continues(c: &Context<'_, '_>, it: &Item<'_>) -> bool {
    c.next.is_none_or(|n| it.facts.first().is_some_and(|f| n.runs.row(f.key).and_then(|r| facts::run(n, r)).is_some_and(|g| facts::same_run(f, &g) && (g.end.is_none() || g.end == Some(n.hour)))))
}

fn items<'a>(model: &TimelineModel, runs: &[RunFacts<'a>], scale: Scale, now: i32) -> Vec<Item<'a>> {
    let mut out: Vec<Item<'a>> = Vec::new();
    for (k, f) in runs.iter().enumerate() {
        if hidden_paint(model, f.paint) {
            continue;
        }
        let end = f.end.map_or(now, |e| e.saturating_add(1));
        if let Some(prev) = out.last_mut()
            && !prev.open
            && f.end.is_some()
            && f64::from(end - f.start) < scale.grain
            && f64::from(f.start - prev.end) < scale.grain
            && f.start >= prev.end
            && prev.facts.last().is_some_and(|last| interchangeable(last, f))
        {
            prev.end = end;
            prev.facts.push(f.clone());
            prev.caches.push(k);
            continue;
        }
        out.push(Item { facts: vec![f.clone()], caches: vec![k], start: f.start, end, open: f.end.is_none(), shape: f.shape });
    }
    out
}

fn label_of<'a>(it: &Item<'_>, caches: &'a [RunCache]) -> Option<&'a (ShapedText, Look)> {
    it.caches.last().and_then(|&k| caches.get(k)).and_then(|rc| rc.label.as_ref())
}

fn gap_edges(c: &Context<'_, '_>, it: &Item<'_>) -> (f32, f32) {
    let edge = c.cx.styles.table.partial_tab_w;
    let lead = it.facts.first().is_some_and(|f| f.since == Since::By);
    let trail = !it.open && it.facts.last().is_some_and(|f| f.until == Until::Unseen);
    (if lead { edge } else { 0.0 }, if trail { edge } else { 0.0 })
}

fn inside_step(c: &Context<'_, '_>) -> i32 {
    let per_px = 1.0 / crate::window::hours_px(c.window, c.geo.plot);
    let step = (per_px.log2() * f64::from(c.cx.styles.timeline.inside_step_count)).floor();
    if step.is_finite() { step as i32 } else { 0 }
}

#[expect(clippy::too_many_arguments, reason = "a label's place is decided from the lane's items, their scale, the labels already placed and the art before it")]
fn place_of(c: &Context<'_, '_>, scale: Scale, step: i32, kind: Kind, items: &[Item<'_>], k: usize, covered: i32, caches: &[RunCache], art: bool) -> Place {
    let st = &c.cx.styles.timeline;
    let it = &items[k];
    if label_of(it, caches).is_none() || it.shape == Shape::Event || kind == Kind::Group || c.geo.compact {
        return Place::Hidden;
    }
    let end_now = if it.open { m_end(c) } else { it.end };
    let start = it.start.max(c.window.start);
    let hours = f64::from(end_now - start);
    if kind != Kind::Group && it.shape == Shape::Bar && hours >= f64::from(st.min_run) * scale.grain {
        let n = f64::from(st.inside_step_count);
        let exact = 1.0 / crate::window::hours_px(c.window, c.geo.plot);
        let (least, most) = if it.open { (exact, exact) } else { ((f64::from(step) / n).exp2(), (f64::from(step.saturating_add(1)) / n).exp2()) };
        let px = (hours / most) as f32;
        let (lead, trail) = gap_edges(c, it);
        let lead = if start == it.start { lead } else { 0.0 };
        let lead = if art { lead + bar_art(st) } else { lead };
        let room = px - lead - trail - st.run_label_gap - st.run_label_gap;
        let words = it.facts.last().and_then(RunFacts::label_said).filter(|_| px >= st.inside_min && room > 0.0).and_then(|l| c.cx.fit_words(&l.drawn, st.inside_font, room));
        if let Some(words) = words {
            let from = c.data(start) + (f64::from(lead + st.run_label_gap) * least) as f32;
            let to = c.data(start) + (f64::from(lead + st.run_label_gap + words.width) * most) as f32;
            let clear = items.iter().enumerate().all(|(j, o)| {
                let (a, b) = extent(c, scale, o);
                j == k || b <= from || a >= to
            });
            if clear {
                return Place::Inside { room, from: start };
            }
        }
    }
    if fits(c, scale, items, k, covered, caches) { Place::After } else { Place::Hidden }
}

fn fits(c: &Context<'_, '_>, scale: Scale, items: &[Item<'_>], k: usize, covered: i32, caches: &[RunCache]) -> bool {
    let st = &c.cx.styles.timeline;
    let it = &items[k];
    let Some((text, _)) = label_of(it, caches) else { return false };
    let end = it.end;
    let last = c.window.end.min(m_end(c));
    let next = items.get(k + 1).map_or(last, |o| o.start.max(end).min(last));
    let room = if covered > end { 0 } else { next - end };
    let needed = f64::from(st.run_label_gap + text.width + st.run_label_gap) * scale.coarse();
    end >= c.window.start && f64::from(room) >= needed && !text.truncated
}

fn extent(c: &Context<'_, '_>, scale: Scale, it: &Item<'_>) -> (f32, f32) {
    let st = &c.cx.styles.timeline;
    let x0 = c.data(it.start);
    let end_now = if it.open { m_end(c) } else { it.end };
    let xe0 = c.data(end_now);
    let tick_hours = f64::from(st.min_run) * scale.grain;
    match it.shape {
        Shape::Event => {
            let x = x0 + f32::midpoint(0.0, 1.0);
            let half = (f64::from(f32::midpoint(0.0, st.event_size)) * scale.coarse()) as f32;
            (x - half, x + half)
        }
        Shape::Bar if f64::from(end_now - it.start) < tick_hours => {
            let half = (tick_hours * f64::from(f32::midpoint(0.0, 1.0))) as f32;
            let x = f32::midpoint(x0, xe0);
            (x - half, x + half)
        }
        Shape::Bar => (x0, xe0.max(x0)),
    }
}

fn inside(c: &Context<'_, '_>, (a, b): (f32, f32)) -> bool {
    std::iter::once(c.window).chain(c.next_window).any(|w| a < c.data(w.end) && b > c.data(w.start))
}

fn hidden_paint(model: &TimelineModel, paint: Option<Paint>) -> bool {
    let spec = &model.spec.0;
    !spec.hidden.is_empty() && spec.legend.iter().any(|e| e.paint == paint && widget_core::legend_toggle::is_hidden(&spec.hidden, &e.id()))
}

fn ink_of(paint: Option<Paint>, cx: &Ctx<'_>) -> Color {
    paint.map_or_else(|| cx.ink(cx.styles.timeline.run_fill), |p| p.resolve(cx.tokens))
}

fn faded(c: Color, by: f32) -> Color {
    Color::rgba(c.r(), c.g(), c.b(), (f32::from(c.a()) * by).round() as u8)
}

fn tone_of(it: &Item<'_>) -> Tone {
    it.facts.last().and_then(|f| f.tone).unwrap_or(if it.open { Tone::Full } else { Tone::Light })
}

fn tone_ink(c: &Context<'_, '_>, kind: Kind, it: &Item<'_>, first: &RunFacts<'_>) -> Color {
    let st = &c.cx.styles.timeline;
    if kind == Kind::Group && first.paint.is_none() {
        return c.cx.ink(scene_style::ColourRole::DataTrack);
    }
    let base = ink_of(drawn(c.series, first.paint), c.cx);
    match tone_of(it) {
        Tone::Full | Tone::Outline => base,
        Tone::Light => faded(base, st.ended_opacity),
        Tone::Lighter => faded(base, st.lighter_opacity),
    }
}

fn bar_band(c: &Context<'_, '_>, line: &Line, lane: &LaneFacts<'_>) -> (f32, f32) {
    let st = &c.cx.styles.timeline;
    let height = if lane.kind == Kind::Group {
        st.group_rule_height
    } else if line.depth > 0 && lane.flag.is_some() && !c.geo.compact {
        let label = c.cx.ty(st.inside_font).line_height;
        (label + st.run_label_gap).min(line.height - st.run_label_gap).max(st.bar_height)
    } else {
        st.bar_height
    };
    (f32::midpoint(line.height, -height).round(), height)
}

#[expect(clippy::too_many_arguments, reason = "one item is placed from the lane's geometry, its scale and its cached labels together")]
fn item_marks(c: &Context<'_, '_>, scale: Scale, line: &Line, lane: &LaneFacts<'_>, it: &Item<'_>, (place, art): (Place, bool), caches: &[RunCache], out: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let (hx0, hx1) = extent(c, scale, it);
    if !inside(c, (hx0, hx1)) {
        return;
    }
    let h = line.height;
    let mid = f32::midpoint(0.0, h);
    let (y0, bar_h) = bar_band(c, line, lane);
    let y1 = y0 + bar_h;
    let first = it.facts.first().expect("an item holds a run");
    let last = it.facts.last().expect("an item holds a run");
    let subject: Arc<str> = Arc::from(lane.key.as_str());
    let ink = tone_ink(c, lane.kind, it, first);
    let outlined = lane.kind != Kind::Group && tone_of(it) == Tone::Outline;
    let x0 = c.data(it.start);
    let end_now = if it.open { m_end(c) } else { it.end };
    let end_then = if it.open { next_end(c, first) } else { end_now };
    let (xe0, xe1) = (c.data(end_now), c.data(end_then));
    let hours = f64::from(end_now - it.start);
    let tick_hours = f64::from(st.min_run) * scale.grain;
    let half_tick = (tick_hours * f64::from(f32::midpoint(0.0, 1.0))) as f32;
    let in_gap = first.since == Since::By || (!it.open && last.until == Until::Unseen);
    let run = |f: &RunFacts<'_>| Mark::Own(Some(TimelineTarget::Run(lane.key.clone(), f.key.clone())));
    let label_in = match place {
        Place::Inside { room, from } => last.label_said().and_then(|said| {
            let lead = if from == it.start { gap_edges(c, it).0 } else { 0.0 };
            let lead = if art { lead + bar_art(st) } else { lead };
            let text = cx.fit_words(&said.drawn, st.inside_font, room.max(0.0))?;
            let whole = cx.text.width(&said.drawn, &cx.ty(st.inside_font));
            if text.truncated && text.width < f32::midpoint(whole, 0.0) {
                return None;
            }
            let text = shifted(text, lead + st.run_label_gap);
            let per_px = (1.0 / crate::window::hours_px(c.window, c.geo.plot)) as f32;
            let lx = c.data(from);
            let clear = (lx + lead * per_px, lx + (lead + st.run_label_gap + text.width + st.run_label_gap) * per_px);
            Some((said, lx, text, clear))
        }),
        _ => None,
    };
    let band = match it.shape {
        Shape::Event => {
            let band = (mid - f32::midpoint(0.0, st.event_size), mid + f32::midpoint(0.0, st.event_size));
            out.push(run(first));
            if in_gap {
                out.push(Mark::Hatch { rect: Tween::from(Rect::new(hx0, band.0, hx1, band.1)), radius: 0.0 });
            }
            band
        }
        Shape::Bar if hours < tick_hours => {
            let x = Tween::new(f32::midpoint(x0, xe0), f32::midpoint(x0, xe1));
            let inset = f32::midpoint(0.0, st.min_run);
            out.push(run(last));
            out.push(Mark::Line { ends: x.map(|x| (Point::new(x, y0 + inset), Point::new(x, y1 - inset))), width: st.min_run, ink });
            if in_gap {
                out.push(Mark::Hatch { rect: x.map(|x| Rect::new(x - half_tick, y0, x + half_tick, y1)), radius: 0.0 });
            }
            (y0, y1)
        }
        Shape::Bar if outlined => {
            let radius = cx.radius(st.bar_radius).min(bar_h);
            out.push(run(last));
            out.push(Mark::Outline { rect: Tween::new(Rect::new(x0, y0, xe0, y1), Rect::new(x0, y0, xe1, y1)), radius, ink });
            (y0, y1)
        }
        Shape::Bar => {
            let radius = cx.radius(st.bar_radius).min(bar_h);
            out.push(run(last));
            out.push(Mark::Rect { rect: Tween::new(Rect::new(x0, y0, xe0, y1), Rect::new(x0, y0, xe1, y1)), radius, ink });
            if drawn(c.series, first.paint).is_some_and(|p| c.alike.contains(&p)) {
                let (a, b) = label_in.as_ref().map_or((xe0.max(xe1), xe0.max(xe1)), |(.., clear)| *clear);
                if a > x0 {
                    out.push(Mark::Stripes { rect: Tween::new(Rect::new(x0, y0, a.min(xe0), y1), Rect::new(x0, y0, a.min(xe1), y1)), radius });
                }
                if xe0.max(xe1) > b {
                    out.push(Mark::Stripes { rect: Tween::new(Rect::new(b, y0, xe0.max(b), y1), Rect::new(b, y0, xe1.max(b), y1)), radius });
                }
            }
            let edge = (f64::from(cx.styles.table.partial_tab_w) * scale.grain) as f32;
            if first.since == Since::By {
                let w = edge.min(xe0 - x0);
                out.push(Mark::Hatch { rect: Tween::from(Rect::new(x0, y0, x0 + w, y1)), radius: 0.0 });
            }
            if !it.open && last.until == Until::Unseen {
                let w = edge.min(xe0 - x0);
                out.push(Mark::Hatch { rect: Tween::from(Rect::new(xe0 - w, y0, xe0, y1)), radius: 0.0 });
            }
            (y0, y1)
        }
    };
    if let Some((said, lx, shown, _)) = label_in {
        let on = if outlined {
            cx.ink(if said.look.is_missing() { st.sub_ink } else { st.run_label_ink })
        } else {
            let ground = mix(cx.ink(scene_style::ColourRole::GlassPanelFlat), Color::rgba(ink.r(), ink.g(), ink.b(), u8::MAX), f32::from(ink.a()) / f32::from(u8::MAX));
            widget_core::ctx::readable_on(ground, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark))
        };
        let y = baseline(y0, bar_h, &shown);
        out.push(Mark::Text { origin: Tween::from(Point::new(lx, y)), text: shown, ink: on });
        let id = last.id;
        out.push(Mark::Shown { subject: subject.clone(), fact: format!("label {id}"), shown: Shown::of(said.look) });
    }
    if it.shape == Shape::Bar && hours >= tick_hours && !it.open && last.until == Until::Seen {
        let stroke = (f64::from(st.mark_stroke) * scale.grain) as f32;
        let cap = if lane.kind == Kind::Group && first.paint.is_none() { cx.ink(st.chevron_mark) } else { ink_of(drawn(c.series, first.paint), cx) };
        out.push(Mark::Rect { rect: Tween::from(Rect::new(xe0 - stroke.min(xe0 - x0), y0, xe0, y1)), radius: 0.0, ink: cap });
    }
    if place == Place::After
        && let Some((text, look)) = label_of(it, caches)
    {
        let ink = if look.is_missing() { cx.ink(st.sub_ink) } else { cx.ink(st.run_label_ink) };
        let shown = shifted(text.clone(), st.run_label_gap);
        let y = baseline(0.0, h, &shown);
        out.push(Mark::Text { origin: Tween::new(Point::new(xe0, y), Point::new(xe1, y)), text: shown, ink });
        let id = last.id;
        out.push(Mark::Shown { subject: subject.clone(), fact: format!("label {id}"), shown: Shown::of(*look) });
    }
    let label_fact = format!("label {}", last.id);
    if last.label_said().is_some_and(|said| said.look.is_missing()) && !out.iter().any(|m| matches!(m, Mark::Shown { fact, .. } if *fact == label_fact)) {
        out.push(Mark::Shown { subject: subject.clone(), fact: label_fact, shown: Shown::Missing });
    }
    if art
        && let Some(a) = last.icon
        && unshown(a, cx).is_some()
    {
        out.push(Mark::Shown { subject: subject.clone(), fact: format!("art {}", last.id), shown: Shown::Missing });
    }
    out.push(Mark::Own(None));
    let mut spoken = Vec::new();
    let n = it.facts.len();
    let gaps: Vec<(f32, f32)> = facts::gaps_over(&c.model.spec.0, c.model.hour, i32::MIN, i32::MAX).map(|g| (c.data(g.first), c.data(g.last.saturating_add(1)))).collect();
    let mut widest: Option<(f32, f32)> = None;
    for (j, (f, &ci)) in it.facts.iter().zip(&it.caches).enumerate() {
        let rc = &caches[ci];
        let (a, b) = if n == 1 {
            (hx0, hx1)
        } else {
            let a = if j == 0 { hx0 } else { c.data(f.start) };
            let b = it.facts.get(j + 1).map_or(hx1, |g| c.data(g.start));
            (a, b.max(a))
        };
        if !inside(c, (a, b)) {
            continue;
        }
        out.push(Mark::Shown { subject: subject.clone(), fact: format!("run {}", f.id), shown: rc.shown });
        for (x0, x1) in cut((a, b), &gaps) {
            if widest.is_none_or(|(w0, w1)| x1 - x0 > w1 - w0) {
                widest = Some((x0, x1));
            }
        }
        spoken.push(rc.speech.clone());
    }
    if let Some((x0, x1)) = widest {
        let at = it.caches.first().map_or(0, |&k| u32::try_from(k).unwrap_or(u32::MAX).saturating_add(1));
        let name = format!("{}, run {}", spoken.join("; "), place_said(at, u32::try_from(caches.len()).unwrap_or(u32::MAX)));
        out.push(Mark::Node { key: Key::of(("timeline", "run node", first.key.as_str())), role: Role::Point, rect: Rect::new(x0, band.0, x1, band.1), name, value: None, parent: lane_node(lane.key) });
    }
}

fn cut((a, b): (f32, f32), gaps: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut pieces = Vec::new();
    let mut x = a;
    for &(g0, g1) in gaps.iter().filter(|(g0, g1)| *g0 < b && *g1 > a) {
        if g0 > x {
            pieces.push((x, g0));
        }
        x = x.max(g1);
    }
    if x < b {
        pieces.push((x, b));
    }
    pieces
}

fn m_end(c: &Context<'_, '_>) -> i32 {
    c.model.hour.saturating_add(1)
}

fn next_end(c: &Context<'_, '_>, f: &RunFacts<'_>) -> i32 {
    let Some(n) = c.next else { return m_end(c) };
    match n.runs.row(f.key).and_then(|r| facts::run(n, r)) {
        Some(g) if facts::same_run(f, &g) => g.end.map_or(n.hour.saturating_add(1), |e| e.saturating_add(1)),
        _ => m_end(c),
    }
}

fn edge_marks(c: &Context<'_, '_>, line: &Line, lane: &LaneFacts<'_>, live: &[&Item<'_>]) -> Vec<Mark> {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let (y0, height) = bar_band(c, line, lane);
    let mut out = Vec::new();
    for it in live {
        if it.shape != Shape::Bar {
            continue;
        }
        if !continues(c, it) {
            continue;
        }
        let base = ink_of(drawn(c.series, it.facts.first().and_then(|f| f.paint)), cx);
        let ink = mix(base, cx.ink(st.leading_edge_line), st.leading_edge_opacity);
        out.push(Mark::Rect { rect: Tween::from(Rect::new(-st.leading_edge, y0, 0.0, y0 + height)), radius: 0.0, ink });
    }
    out
}

fn axis_marks(c: &Context<'_, '_>, step: widget_core::date_axis::Step, sliding: bool, chip: Option<(f32, f32)>) -> Vec<Mark> {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    if c.scale.is_none() {
        return Vec::new();
    }
    let geo = c.geo;
    let mut out = Vec::new();
    let all: Vec<Tick> = ticks(c.window, step, geo.plot, (geo.compact, sliding), cx);
    let hair = cx.hairline();
    let minor = faded(cx.ink(st.tick_grid), st.minor_grid_opacity);
    let rule = (c.data(c.window.start), c.data(c.window.end));
    out.push(Mark::Line { ends: Tween::from((Point::new(rule.0, geo.axis.y0), Point::new(rule.1, geo.axis.y0))), width: hair, ink: cx.ink(st.tick_grid) });
    for t in &all {
        let x = c.data(t.hour);
        let grid = if t.year { cx.ink(st.tick_grid) } else { minor };
        out.push(Mark::Line { ends: Tween::from((Point::new(x, geo.top), Point::new(x, geo.axis.y0))), width: hair, ink: grid });
        if t.labelled {
            let ink = cx.ink(if t.year { st.year_ink } else { st.tick_ink });
            let text = cx.shape(&t.text, st.tick_font, None);
            let px = x_of(c.window, geo.plot, t.hour);
            if chip.is_some_and(|(a, b)| px + text.width > a && px < b) {
                continue;
            }
            let y = baseline(geo.axis.y0, geo.axis.height(), &text);
            out.push(Mark::Text { origin: Tween::from(Point::new(x, y)), text, ink });
        }
    }
    out
}

fn gap_marks(c: &Context<'_, '_>, shown_extent: f32, scroll: f32, placed: &[Placed]) -> Vec<Mark> {
    let geo = c.geo;
    let bottom = geo.rows_top + shown_extent.min(geo.viewport).max(0.0);
    let mut out = Vec::new();
    let hatch_radius = 0.0;
    for g in facts::gaps_over(&c.model.spec.0, c.model.hour, c.window.start, c.window.end) {
        let (x0, x1) = (c.data(g.first), c.data(g.last.saturating_add(1)));
        let seam = |y: f32| y.round().max(geo.rows_top.round()).min(bottom);
        if geo.rows_top.round() > geo.top {
            out.push(Mark::Hatch { rect: Tween::from(Rect::new(x0, geo.top, x1, geo.rows_top.round())), radius: hatch_radius });
        }
        for (k, p) in placed.iter().enumerate() {
            let y0 = seam(geo.rows_top + p.top - scroll);
            let y1 = if k + 1 == placed.len() { bottom } else { seam(geo.rows_top + p.top + p.height - scroll) };
            if y1 <= y0 {
                continue;
            }
            let owner = (p.kind != Kind::Heading).then(|| TimelineTarget::Gap(p.key.clone(), g.first));
            let owned = owner.is_some();
            out.push(Mark::Own(owner));
            out.push(Mark::Hatch { rect: Tween::from(Rect::new(x0, y0, x1, y1)), radius: hatch_radius });
            if owned {
                out.push(Mark::Own(None));
            }
        }
        let lanes_end = if placed.is_empty() { geo.rows_top.round() } else { bottom };
        if geo.axis.y0 > lanes_end {
            out.push(Mark::Hatch { rect: Tween::from(Rect::new(x0, lanes_end, x1, geo.axis.y0)), radius: hatch_radius });
        }
        let rect = Rect::new(x0, geo.top, x1, geo.axis.y0.max(geo.top));
        gap_reading(&g, rect, &mut out);
    }
    out
}

fn gap_reading(g: &GapFacts<'_>, rect: Rect, out: &mut Vec<Mark>) {
    out.push(Mark::Shown { subject: Arc::from("gaps"), fact: format!("gap {}", g.first), shown: Shown::Missing });
    out.push(Mark::Node { key: Key::of(("timeline", "gap node", g.first)), role: Role::Label, rect, name: g.speech(), value: None, parent: list_key() });
}

fn playhead_x(c: &Context<'_, '_>) -> f32 {
    x_of(c.window, c.geo.plot, c.model.hour.saturating_add(1))
}

fn date_chip(c: &Context<'_, '_>, prior: Option<&DateChip>) -> Option<DateChip> {
    let geo = c.geo;
    let x = playhead_x(c);
    if c.scale.is_none() || x < geo.plot.0 || x > geo.plot.1 {
        return None;
    }
    let room = Rect::new(geo.plot.0, geo.axis.y0, geo.plot.1, geo.axis.y1);
    Some(widget_core::date_chip::place(c.model.hour, true, x, room, prior, c.cx))
}

fn playhead_marks(c: &Context<'_, '_>, chip: Option<&DateChip>, placed: &[Placed], scroll: f32) -> Vec<Mark> {
    let cx = c.cx;
    let st = &cx.styles.timeline;
    let geo = c.geo;
    let ink = cx.ink(st.playhead);
    let bottom = chip.map_or(geo.axis.y0, |c| c.rect.y0);
    let half = f32::midpoint(0.0, st.playhead_width);
    let x = playhead_x(c);
    let mut out = Vec::new();
    let mut top = geo.top;
    let line = |a, b| Mark::Rect { rect: Tween::from(Rect::new(-half, a, half, b)), radius: 0.0, ink };
    for row in placed.iter().filter(|p| p.spans_plot) {
        let crosses = row.head.iter().any(|m| matches!(m, Mark::Text { origin, text, .. } if origin.from.x <= x && x <= origin.from.x + text.width + st.plot_gap));
        if crosses {
            let y = geo.rows_top + row.top - scroll;
            if top < y {
                out.push(line(top, y));
            }
            top = top.max(y + if row.run_offset > 0.0 { row.run_offset } else { row.height });
        }
    }
    if top < bottom {
        out.push(line(top, bottom));
    }
    if let Some(chip) = chip {
        out.push(Mark::Chip(DateChip { rect: chip.rect.translate(-x, 0.0), ..chip.clone() }));
    }
    out
}

fn focus_marks(c: &Context<'_, '_>, lines: &[Line], vis: &[u32], whole: f32, scroll: f32) -> Vec<Mark> {
    let l = &c.state.list;
    let Some(TimelineTarget::Run(lane, run)) = l.focus.as_ref().filter(|_| l.keyboard) else { return Vec::new() };
    let geo = c.geo;
    let Some(line) = c.model.lanes.position(lane).and_then(|i| vis.get(i)).and_then(|&v| lines.get(usize::try_from(v).ok()?)) else { return Vec::new() };
    let Some(row) = c.model.runs.row(run) else { return Vec::new() };
    let Some(start) = start_of(row).and_then(|h| i32::try_from(h).ok()) else { return Vec::new() };
    let end = end_of(row).and_then(|h| i32::try_from(h).ok()).map_or(c.model.hour, |e| e).saturating_add(1);
    let x = |h: i32| x_of(c.window, geo.plot, h).clamp(geo.plot.0, geo.plot.1);
    let y = geo.rows_top + line.top - scroll;
    let bottom = geo.rows_top + whole;
    if y + line.height <= geo.rows_top || y >= bottom || x(end) <= geo.plot.0 || x(start) >= geo.plot.1 {
        return Vec::new();
    }
    let ring = c.cx.styles.timeline.event_size;
    let (x0, x1) = (x(start), x(end).max(x(start)));
    let grow = f32::midpoint(0.0, (ring - (x1 - x0)).max(0.0));
    vec![Mark::Ring { rect: Rect::new(x0 - grow, y, x1 + grow, y + line.height) }]
}

fn empty_marks() -> Vec<Mark> {
    vec![Mark::Shown { subject: Arc::from("timeline"), fact: "lanes".to_owned(), shown: Shown::Withheld }]
}
