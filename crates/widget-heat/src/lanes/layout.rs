use std::collections::HashMap;
use std::sync::Arc;

use game_model::calendar::{first_hour_of_month, game_date};
use scene_marks::{Color, Rect, ShapedText, Stamp, Tween};
use scene_style::TypeRole;
use widget_core::art::unshown;
use widget_core::date::{format_day, month_tick, year_tick};
use widget_core::model::{Cell, RowKey};
use widget_core::paint::{MissingStub, missing_stub};
use widget_core::stamp::row_stamp;
use widget_core::{Art, Ctx, Fact, ListState, Look, Previous, Rows, Shown, TextValue};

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
}

impl LaneTarget {
    pub fn lane(&self) -> &RowKey {
        match self {
            LaneTarget::Lane(k) | LaneTarget::Readout(k) | LaneTarget::Run(k, _) | LaneTarget::Hole(k, _) => k,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanesState {
    pub list: ListState<LaneTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TileLook {
    Ramp { t: f32, hatch: bool },
    Hatch,
    Fill(Color),
    Track,
    Nothing,
    Stripes { stripes: Vec<(f32, f32, Color)>, rest: Option<(f32, f32)> },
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
    pub swatch: Option<(Rect, TileLook)>,
    pub text: Option<(f32, ShapedText, Color)>,
    pub secondary: Option<(f32, ShapedText, Color)>,
    pub missing: Option<MissingStub>,
    pub tab: Option<f32>,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DateChip {
    pub label: String,
    pub text: ShapedText,
    pub rect: Rect,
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
    pub name: Option<(f32, ShapedText, Color)>,
    pub name_tab: Option<f32>,
    pub name_shown: Shown,
    pub track: Rect,
    pub done: Vec<PlacedTile>,
    pub live: Vec<PlacedTile>,
    pub readout: Option<PlacedReadout>,
    pub spoken: (String, String, String),
    pub signature: (usize, Option<RowKey>, usize, Option<Run>),
    pub done_stamp: Stamp,
    pub live_stamp: Stamp,
    pub done_reach: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Geo {
    pub body: Rect,
    pub legend: Option<Rect>,
    pub rows_top: f32,
    pub viewport: f32,
    pub axis: Rect,
    pub name_x1: f32,
    pub plot: Rect,
    pub readout: Option<Rect>,
    pub row_h: f32,
    pub extent: f32,
    pub start: i32,
    pub end: i32,
    pub flags: bool,
}

impl Geo {
    pub fn x(&self, hour: i32) -> f32 {
        let span = f64::from(self.end) + 1.0 - f64::from(self.start);
        let f = if span > 0.0 { (f64::from(hour) - f64::from(self.start)) / span } else { 0.0 };
        (f64::from(self.plot.x0) + f.clamp(0.0, 1.0) * f64::from(self.plot.width())) as f32
    }
}

#[derive(Clone, Debug)]
pub struct LanesLayout {
    pub geo: Geo,
    pub scroll: f32,
    pub tops: Vec<(f32, f32)>,
    pub window: (usize, usize),
    pub index: Index,
    pub census: Census,
    pub legend: Legend,
    pub legend_marks: legend::Placed,
    pub ticks: Vec<(f32, ShapedText)>,
    pub playhead_chip: Option<DateChip>,
    pub hover_chip: Option<(f32, DateChip)>,
    pub gap_bridges: Vec<Rect>,
    pub visible: Vec<PlacedLane>,
    pub playhead: Tween<f32>,
    pub chrome: Stamp,
    pub overlay: Stamp,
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
        let i = self.model.lanes.position(target.lane())?;
        if facts::is_section(self.model, i) {
            return None;
        }
        let ix = &self.layout.index;
        let valid = match target {
            LaneTarget::Lane(_) => true,
            LaneTarget::Readout(_) => self.layout.geo.readout.is_some(),
            LaneTarget::Run(lane, s) => ix.starting(self.model, lane, *s).is_some(),
            LaneTarget::Hole(lane, s) => facts::hole_starts(self.model, ix, lane, *s),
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
}

fn fits(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

fn legend_of(model: &LanesModel, census: &Census, cx: &Ctx<'_>) -> Legend {
    let st = &cx.styles.heat_lanes;
    let spec = &model.spec.0;
    let entries: Vec<Entry> = spec
        .categories
        .iter()
        .map(|c| Entry { label: c.label.to_string(), look: c.paint.map_or(Sample::Fill(cx.ink(st.track_ground)), |p| Sample::Fill(p.resolve(cx.tokens))) })
        .collect();
    let ramp = census.levels.then(|| legend::ramp_key(&census.span, &spec.scale.format));
    Legend { states: legend::states(&census.seen), ramp, unit: spec.scale.unit.as_deref().map(str::to_owned), entries }
}

fn geometry(model: &LanesModel, body: Rect, legend: &Legend, cx: &Ctx<'_>) -> (Geo, Vec<(f32, f32)>) {
    let st = &cx.styles.heat_lanes;
    let spec = &model.spec.0;
    let width = fits(body.width());
    let legend_h = if legend.is_empty() { 0.0 } else { st.legend_height * legend::rows(legend, width, cx) as f32 };
    let rows_top = (body.y0 + legend_h + st.plot_top_pad).min(body.y1);
    let axis_y0 = (body.y1 - st.axis_height).max(rows_top);
    let name_w = if width < st.compact_below { st.name_width_compact } else { st.name_width };
    let ro_w = if width < st.readout_compact_below { st.readout_width_compact } else { st.readout_width };
    let readout = width >= name_w + ro_w + st.plot_min + st.pad + st.pad;
    let name_x1 = (body.x0 + name_w).min(body.x1);
    let plot_x0 = (name_x1 + st.pad).min(body.x1);
    let plot_x1 = if readout { body.x1 - ro_w - st.pad } else { body.x1 }.max(plot_x0);
    let viewport = fits(axis_y0 - rows_top);
    let lanes = (0..model.lanes.len()).filter(|&i| !facts::is_section(model, i)).count();
    let sections = model.lanes.len() - lanes;
    let shared = if lanes > 0 { ((viewport - sections as f32 * st.section_height + st.row_gap) / lanes as f32).floor() - st.row_gap } else { st.row_height };
    let row_h = shared.clamp(st.row_min, st.row_max);
    let mut tops = Vec::with_capacity(model.lanes.len());
    let mut y = 0.0;
    for i in 0..model.lanes.len() {
        let h = if facts::is_section(model, i) { st.section_height } else { row_h };
        tops.push((y, h));
        y += h + if facts::is_section(model, i) { 0.0 } else { st.row_gap };
    }
    let flags = model.lanes.column(col::ART).is_some_and(|a| model.lanes.rows().iter().any(|r| r.cells[a].art().is_some()));
    let geo = Geo {
        body,
        legend: (legend_h > 0.0).then(|| Rect::new(body.x0, body.y0, body.x1, (body.y0 + legend_h).min(body.y1))),
        rows_top,
        viewport,
        axis: Rect::new(plot_x0, axis_y0, plot_x1, body.y1),
        name_x1,
        plot: Rect::new(plot_x0, rows_top, plot_x1, axis_y0),
        readout: readout.then(|| Rect::new(plot_x1 + st.pad, rows_top, body.x1, axis_y0)),
        row_h,
        extent: fits(y - st.row_gap),
        start: spec.start,
        end: spec.end,
        flags,
    };
    (geo, tops)
}

fn date_chip(hour: i32, x: f32, geo: &Geo, prior: Option<&DateChip>, cx: &Ctx<'_>) -> Option<DateChip> {
    let st = &cx.styles.heat_lanes;
    if geo.plot.width() <= 0.0 || geo.axis.height() < st.date_chip_height {
        return None;
    }
    let label = format_day(hour);
    let text = match prior.filter(|c| c.label == label) {
        Some(c) => c.text.clone(),
        None => cx.shape(&label, st.date_chip_font, None),
    };
    let w = (text.width + st.date_chip_pad + st.date_chip_pad).ceil();
    let x0 = (x - f32::midpoint(w, 0.0)).round().min(geo.plot.x1 - w).max(geo.plot.x0);
    let y0 = geo.axis.y0 + st.date_chip_lift;
    Some(DateChip { label, text, rect: Rect::new(x0, y0, x0 + w, y0 + st.date_chip_height) })
}

fn ticks(geo: &Geo, chips: &[Rect], cx: &Ctx<'_>) -> Vec<(f32, ShapedText)> {
    let st = &cx.styles.heat_lanes;
    let (Some(a), Some(b)) = (game_date(geo.start), game_date(geo.end)) else { return Vec::new() };
    let per_year = game_model::calendar::MONTH_NAMES.len() as i32;
    let months = |y: i32, m: u8| y * per_year + i32::from(m) - 1;
    let (k0, k1) = (months(a.year, a.month), months(b.year, b.month));
    let sample = (cx.text.width(&month_tick(a.month, Some(a.year)).unwrap_or_default(), &cx.ty(TypeRole::Label)) + st.tick_gap).max(st.tick_min_spacing);
    let per_month = fits(geo.plot.width()) / (k1 - k0 + 1).max(1) as f32;
    let steps = st.month_steps.map(|s| s.max(1.0) as i32);
    let step = steps.iter().copied().find(|&s| per_month * s as f32 >= sample).or(steps.last().copied()).unwrap_or(1);
    let mut out: Vec<(f32, ShapedText)> = Vec::new();
    let mut shown_year: Option<i32> = None;
    let clear = st.date_chip_clear;
    for k in (k0 + 1)..=k1 {
        if k % step != 0 {
            continue;
        }
        let (year, month) = (k.div_euclid(per_year), u8::try_from(k.rem_euclid(per_year) + 1).unwrap_or(1));
        let Some(h) = first_hour_of_month(year, month) else { continue };
        let label = if month == 1 {
            year_tick(year)
        } else if shown_year != Some(year) {
            month_tick(month, Some(year)).unwrap_or_default()
        } else {
            month_tick(month, None).unwrap_or_default()
        };
        let t = cx.shape(&label, TypeRole::Label, None);
        let x = (geo.x(h) - f32::midpoint(t.width, 0.0)).round();
        let covered = chips.iter().any(|c| x + t.width > c.x0 - clear && x < c.x1 + clear);
        if !covered && x >= geo.plot.x0 && x + t.width <= geo.plot.x1 && out.last().is_none_or(|(px, pt)| px + pt.width + st.tick_gap <= x) {
            shown_year = Some(year);
            out.push((x, t));
        }
    }
    out
}

fn ramp_look(f: &Fact<'_>, census: &Census) -> (TileLook, Shown) {
    let shown = Shown::of(f.text().look);
    match (shown, f.value().measured().and_then(|v| census.span.position(v))) {
        (Shown::Exact | Shown::Partial | Shown::AtLeast, Some(t)) => (TileLook::Ramp { t, hatch: shown != Shown::Exact }, shown),
        (Shown::Withheld, _) => (TileLook::Nothing, Shown::Withheld),
        _ => (TileLook::Hatch, Shown::Missing),
    }
}

fn look_of(t: &TileFacts<'_>, track: Rect, census: &Census, cx: &Ctx<'_>) -> (TileLook, Shown) {
    match &t.said {
        Said::Figure(f) => ramp_look(f, census),
        Said::Category(c, _) => (c.and_then(|c| c.paint).map_or(TileLook::Track, |p| TileLook::Fill(p.resolve(cx.tokens))), Shown::Exact),
        Said::Parts(parts, _) => {
            let h = track.height();
            let mut y = track.y0;
            let mut stripes = Vec::new();
            for p in parts {
                let Some(share) = p.share.value().measured() else { continue };
                let dh = (share.approx_f64() as f32 * h).clamp(0.0, fits(track.y1 - y));
                let colour = p.category.and_then(|c| c.paint).map_or(cx.ink(cx.styles.heat_lanes.track_ground), |paint| paint.resolve(cx.tokens));
                stripes.push((y, y + dh, colour));
                y += dh;
            }
            let shown = t.shown();
            let rest = (shown != Shown::Exact).then_some((y.min(track.y1), track.y1));
            (TileLook::Stripes { stripes, rest }, shown)
        }
    }
}

struct Frame<'a> {
    model: &'a LanesModel,
    next: Option<&'a LanesModel>,
    next_index: Option<Index>,
    geo: &'a Geo,
    census: &'a Census,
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

fn readout(f: &Frame<'_>, runs: &[&Run], rect: Rect, cx: &Ctx<'_>) -> PlacedReadout {
    let st = &cx.styles.heat_lanes;
    let m = f.model;
    let middle = f32::midpoint(rect.y0, rect.y1);
    let sw = Rect::from_size(rect.x0, (middle - f32::midpoint(st.swatch, 0.0)).round(), st.swatch, st.swatch);
    let text_x = sw.x1 + st.swatch_gap;
    match facts::at_hour(m, runs, m.hour) {
        Some(run) => {
            let t = facts::tile(m, &run.tile);
            let (look, shown) = look_of(&t, sw, f.census, cx);
            let tab_room = if matches!(shown, Shown::Partial | Shown::AtLeast) { st.partial_tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
            if shown == Shown::Missing {
                let fact = match &t.said {
                    Said::Figure(f) => f.text().clone(),
                    _ => Fact::new("", std::borrow::Cow::Owned(facts::unread()), &m.spec.0.scale.format).text().clone(),
                };
                return PlacedReadout { rect, swatch: None, text: None, secondary: None, missing: Some(missing_stub(rect, &fact, false, cx)), tab: None, shown };
            }
            let swatch = (!matches!(look, TileLook::Nothing)).then_some((sw, look));
            if let Said::Parts(parts, _) = &t.said
                && let Some(dom) = parts.iter().max_by_key(|p| p.share.value().measured())
            {
                let slot = st.readout_value_width.min(fits(rect.x1 - text_x - tab_room));
                let primary = cx.shape(&dom.share.text().drawn, TypeRole::Data, Some(slot));
                let px = (text_x + slot - primary.width).max(text_x);
                let after = text_x + slot + st.swatch_gap;
                let rest = fits(rect.x1 - after - tab_room);
                let secondary = (rest > 0.0).then(|| (after, cx.shape(dom.label, TypeRole::Body, Some(rest)), cx.ink(st.muted_ink)));
                let end_x = secondary.as_ref().map_or(px + primary.width, |(sx, stxt, _)| sx + stxt.width);
                let tab = (tab_room > 0.0).then(|| end_x + st.partial_tab_gap);
                return PlacedReadout { rect, swatch, text: Some((px, primary, cx.ink(st.name_ink))), secondary, missing: None, tab, shown };
            }
            let printed = t.printed();
            let text = cx.shape(&printed, TypeRole::Data, Some(fits(rect.x1 - text_x - tab_room)));
            let tab = (tab_room > 0.0).then(|| text_x + text.width + st.partial_tab_gap);
            PlacedReadout { rect, swatch, text: Some((text_x, text, cx.ink(st.name_ink))), secondary: None, missing: None, tab, shown }
        }
        None => {
            let fact = Fact::new("", std::borrow::Cow::Owned(facts::unread_at(m, m.hour)), &m.spec.0.scale.format);
            PlacedReadout { rect, swatch: None, text: None, secondary: None, missing: Some(missing_stub(rect, fact.text(), false, cx)), tab: None, shown: Shown::Missing }
        }
    }
}

fn place_lane(f: &Frame<'_>, index: &Index, i: usize, (top, height): (f32, f32), reuse: Option<Vec<PlacedTile>>, cx: &Ctx<'_>) -> PlacedLane {
    let st = &cx.styles.heat_lanes;
    let (m, g) = (f.model, f.geo);
    let key = m.lanes.rows()[i].key.clone();
    let name = facts::lane_name(m, i);
    if facts::is_section(m, i) {
        let t = cx.shape(&name.drawn, TypeRole::Label, Some(fits(g.body.width())));
        return PlacedLane {
            index: i,
            key,
            top,
            height,
            section: Some(t),
            art: None,
            art_unshown: None,
            name: None,
            name_tab: None,
            name_shown: Shown::Exact,
            track: Rect::default(),
            done: Vec::new(),
            live: Vec::new(),
            readout: None,
            spoken: (name.spoken, String::new(), String::new()),
            signature: (0, None, 0, None),
            done_stamp: Stamp::fresh(),
            live_stamp: Stamp::fresh(),
            done_reach: f32::MIN,
        };
    }
    let mut x = g.body.x0;
    let art = m.lanes.column(col::ART).and_then(|c| m.lanes.get(i, c)).and_then(Cell::art).filter(|_| g.flags).map(|a| {
        let r = Rect::from_size(x, (top + f32::midpoint(height, -st.flag_h)).round(), st.flag_w, st.flag_h);
        x += st.flag_w + st.flag_gap;
        (r, a.clone())
    });
    let art_unshown = art.as_ref().and_then(|(_, a)| unshown(a, cx));
    let partial_name = matches!(name.look, Look::Partial | Look::AtLeast);
    let tab_room = if partial_name { st.partial_tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
    let ink = if name.look.is_missing() { cx.ink(st.muted_ink) } else { cx.ink(st.name_ink) };
    let shaped = cx.shape(&name.drawn, TypeRole::Body, Some(fits(g.name_x1 - x - tab_room)));
    let name_tab = partial_name.then(|| x + shaped.width + st.partial_tab_gap);
    let track = Rect::new(g.plot.x0, top + st.track_inset, g.plot.x1, top + height - st.track_inset);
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
        let (look, shown) = look_of(&t, track, f.census, cx);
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
        let tile = PlacedTile { target: LaneTarget::Hole(key.clone(), a), part: 0, rect: rect.into(), look: TileLook::Hatch, shown: Shown::Missing };
        let _ = why;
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
    let ro = g.readout.map(|r| readout(f, &runs, Rect::new(r.x0, top, r.x1, top + height), cx));
    let current = facts::at_hour(m, &runs, m.hour).map(|r| facts::tile(m, &r.tile));
    let printed = current.as_ref().map_or_else(|| facts::missing_at(m, m.hour).to_owned(), TileFacts::printed);
    let spoken_now = current.as_ref().map_or_else(|| format!("Not recorded: {}", facts::missing_at(m, m.hour)), TileFacts::spoken);
    let mut said = vec![spoken_now];
    said.extend(art_unshown.as_ref().map(|a| format!("{a} {}", widget_core::art::ART_UNSHOWN)));
    let closed = runs.iter().filter(|r| r.end.is_some()).count();
    let last_closed = runs.iter().rev().find(|r| r.end.is_some()).map(|r| Run::key(&r.lane, r.start));
    let signature = (closed, last_closed, runs.len(), runs.last().map(|r| (*r).clone()));
    PlacedLane {
        index: i,
        key,
        top,
        height,
        section: None,
        art,
        art_unshown,
        name: Some((x, shaped, ink)),
        name_tab,
        name_shown: Shown::of(name.look),
        track,
        done,
        live,
        readout: ro,
        spoken: (name.spoken, printed, said.join(", ")),
        signature,
        done_stamp: Stamp::fresh(),
        live_stamp: Stamp::fresh(),
        done_reach,
    }
}

fn gap_bridges(model: &LanesModel, geo: &Geo, visible: &[PlacedLane], cx: &Ctx<'_>) -> Vec<Rect> {
    let lanes: Vec<&PlacedLane> = visible.iter().filter(|p| p.section.is_none()).collect();
    if lanes.len() < 1 + 1 || model.spec.0.gaps.is_empty() {
        return Vec::new();
    }
    let playhead = geo.x(model.hour + 1);
    let mut out = Vec::new();
    for gap in model.spec.0.gaps.iter().filter(|g| g.first <= model.hour) {
        let last = gap.last.min(model.hour);
        let x0 = geo.x(gap.first);
        let x1 = geo.x(last + 1).max(x0 + cx.hairline()).min(playhead);
        let x0 = x0.min(x1 - cx.hairline());
        for pair in lanes.windows(1 + 1) {
            let (y0, y1) = (pair[0].track.y1, pair[1].track.y0);
            if y1 > y0 {
                out.push(Rect::new(x0, y0, x1, y1));
            }
        }
    }
    out
}

fn hover_hour(model: &LanesModel, index: &Index, state: &LanesState) -> Option<i32> {
    let target = state.list.hover.as_ref().or(state.list.pinned.as_ref())?;
    let i = model.lanes.position(target.lane())?;
    if facts::is_section(model, i) {
        return None;
    }
    match target {
        LaneTarget::Run(lane, s) if index.starting(model, lane, *s).is_some() => Some(*s),
        LaneTarget::Hole(lane, s) if facts::hole_starts(model, index, lane, *s) => Some(*s),
        _ => None,
    }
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
    let index = Index::of(model, previous.as_ref().map(|p| (&p.layout.index, p.model)));
    let census = match &previous {
        Some(p) if p.model.runs == model.runs && p.model.spec == model.spec && p.model.lanes == model.lanes && p.model.hour == model.hour => p.layout.census.clone(),
        _ => facts::census(model, &index),
    };
    let legend = legend_of(model, &census, cx);
    let (geo, tops) = geometry(model, body, &legend, cx);
    let scroll = state.list.scroll.clamp(0.0, fits(geo.extent - geo.viewport));
    let first = tops.partition_point(|&(t, h)| t + h <= scroll);
    let end = tops.partition_point(|&(t, _)| t < scroll + geo.viewport).max(first);
    let hour_x = |m: &LanesModel| geo.x(m.hour + 1);
    let playhead = Tween::new(hour_x(model), next.map_or(hour_x(model), hour_x));
    let prior_playhead_chip = previous.as_ref().and_then(|p| p.layout.playhead_chip.as_ref());
    let prior_hover_chip = previous.as_ref().and_then(|p| p.layout.hover_chip.as_ref().map(|(_, c)| c));
    let playhead_chip = (model.hour >= geo.start && model.hour <= geo.end).then(|| date_chip(model.hour, hour_x(model), &geo, prior_playhead_chip, cx)).flatten();
    let hover_chip = hover_hour(model, &index, state).and_then(|h| {
        let hx = geo.x(h).clamp(geo.plot.x0, geo.plot.x1);
        date_chip(h, hx, &geo, prior_hover_chip, cx).map(|c| (hx, c))
    });
    let chips: Vec<Rect> = playhead_chip.iter().map(|c| c.rect).chain(hover_chip.iter().map(|(_, c)| c.rect)).collect();
    let ticks = ticks(&geo, &chips, cx);
    let legend_marks = geo.legend.map(|r| legend::place(&legend, r, st.legend_step_width, st.legend_ramp_radius, cx)).unwrap_or_default();
    let next_index = next.map(|n| Index::of(n, None));
    let frame = Frame { model, next, next_index, geo: &geo, census: &census };
    let mut chrome = Stamp::fresh();
    let mut overlay = Stamp::fresh();
    let mut old: HashMap<RowKey, PlacedLane> = HashMap::new();
    let mut prior: Option<(&LanesModel, bool)> = None;
    let mut prev_index: Option<Index> = None;
    if let Some(p) = previous {
        let pl = p.layout;
        let same_ctx = pl.geo == geo && pl.census == census && pl.tops == tops && p.model.spec == model.spec;
        if same_ctx && pl.legend_marks == legend_marks && pl.ticks == ticks && pl.playhead_chip == playhead_chip {
            chrome = pl.chrome;
        }
        if p.state == state && same_ctx && p.model == model && p.next == next {
            overlay = pl.overlay;
        }
        old = pl.visible.into_iter().map(|l| (l.key.clone(), l)).collect();
        prior = Some((p.model, same_ctx));
        prev_index = Some(pl.index);
    }
    let mut visible = Vec::with_capacity(end - first);
    for i in first..end {
        let key = &model.lanes.rows()[i].key;
        let held = match (prior, old.remove(key)) {
            (Some((pm, true)), Some(p)) => pm.lanes.position(key).map(|j| (pm, j, p)),
            _ => None,
        };
        let done = held.as_ref().zip(prev_index.as_ref()).and_then(|((pm, j, p), pix)| {
            let head = row_stamp((&model.lanes, i), Some(((&pm.lanes, *j), p.done_stamp)), None, p.top == tops[i].0 && p.height == tops[i].1);
            let closed_now = index.runs(model, key).filter(|r| r.end.is_some());
            let closed_then = pix.runs(pm, key).filter(|r| r.end.is_some());
            let unclamped = p.done_reach <= geo.x(pm.hour + 1) && p.done_reach <= geo.x(model.hour + 1);
            (head == p.done_stamp && unclamped && closed_now.eq(closed_then)).then(|| p.done.clone())
        });
        let mut placed = place_lane(&frame, &index, i, tops[i], done.clone(), cx);
        if let (Some(_), Some((_, _, p))) = (done, held) {
            placed.done_stamp = p.done_stamp;
            placed.done_reach = p.done_reach;
            if placed.live == p.live && placed.readout == p.readout && placed.name == p.name && placed.spoken == p.spoken {
                placed.live_stamp = p.live_stamp;
            }
        }
        visible.push(placed);
    }
    let gap_bridges = gap_bridges(model, &geo, &visible, cx);
    LanesLayout { geo, scroll, tops, window: (first, end), index, census, legend, legend_marks, ticks, playhead_chip, hover_chip, gap_bridges, visible, playhead, chrome, overlay }
}
