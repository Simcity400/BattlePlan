use std::sync::Arc;

use scene_marks::Rect;
use widget_core::date::format_hour_span;
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::{Cell, RowKey};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::value::Reason;
use widget_core::{Button, Ctx, Drawn, Family, Input, Intent, Out, Previous, Rows, Shown, TextValue};

use crate::lanes::facts;
use crate::lanes::layout::{self, Drag, LaneTarget, LanesLayout, LanesState};
use crate::lanes::marks;
use crate::lanes::model::{LanesModel, Run, Score, col};

pub struct HeatLanes;

pub const VALUE: &str = "Value";
pub const PICKS: &str = "regions";
pub const ORDER: &str = "laneOrder";
const LEGEND: &str = "legend";

fn lane_keys(model: &LanesModel, layout: &LanesLayout) -> Vec<RowKey> {
    layout.shown_keys(model).cloned().collect()
}

fn arcs(keys: impl IntoIterator<Item = RowKey>) -> Vec<Arc<str>> {
    keys.into_iter().map(|k| Arc::from(k.as_str())).collect()
}

fn pressed_lane(input: &Input<LaneTarget>, model: &LanesModel, layout: &LanesLayout) -> Option<Drag> {
    let Input::Press { at, over: Some(hit), button: Button::Primary } = input else { return None };
    let LaneTarget::Lane(key) = &hit.target else { return None };
    if layout.shown_keys(model).nth(1).is_none() {
        return None;
    }
    let rect = layout.lane_rect(model, key)?;
    Some(Drag { key: key.clone(), from: *at, at: *at, grab: at.y - rect.y0, moved: false })
}

impl Family for HeatLanes {
    type Model = LanesModel;
    type State = LanesState;
    type Layout = LanesLayout;
    type Target = LaneTarget;
    type Hover = Option<LaneTarget>;

    fn layout(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>) -> LanesLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, HeatLanes>) -> LanesLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &LanesModel, layout: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &LanesModel, layout: &LanesLayout, state: &LanesState, input: &Input<LaneTarget>, cx: &Ctx<'_>) -> (LanesState, Vec<Intent>) {
        let rules = ListRules::of(cx);
        let mut s = state.clone();
        let mut intents = Vec::new();
        match input {
            Input::Move { at, .. } => {
                s.at = Some(*at);
                if let Some(d) = &mut s.drag {
                    d.at = *at;
                    d.moved |= (at.y - d.from.y).abs() > rules.click_slop;
                }
            }
            Input::Leave => {
                s.at = None;
                s.drag = None;
            }
            Input::Press { .. } => s.drag = pressed_lane(input, model, layout),
            Input::Release { .. } => {
                if let Some(d) = s.drag.take().filter(|d| d.moved) {
                    let dropped = layout::layout(model, None, &LanesState { drag: Some(d), ..state.clone() }, layout.geo.body, cx);
                    let order = layout::dropped_order(model, &dropped);
                    intents.push(Intent::Rows { option: ORDER.into(), keys: arcs(order.iter().cloned()) });
                    s.order = Some(order);
                }
            }
            _ => {}
        }
        let (list, events) = s.list.reduce(input, &layout.rows(model), &rules);
        s.list = list;
        for e in events {
            match e {
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
                ListEvent::Activate(LaneTarget::Remove(key)) => {
                    let keys = lane_keys(model, layout).into_iter().filter(|k| *k != key);
                    intents.push(Intent::Rows { option: PICKS.into(), keys: arcs(keys) });
                }
                ListEvent::Activate(LaneTarget::Legend(id)) if widget_core::legend_toggle::is_more(&id) => s.legend_open = !s.legend_open,
                ListEvent::Activate(LaneTarget::Legend(id)) => {
                    let ids: Vec<Arc<str>> = model.spec.0.categories.iter().map(|c| c.key.clone()).collect();
                    intents.extend(widget_core::legend_toggle::intent(&model.spec.0.hidden, &ids, &id));
                }
                ListEvent::Activate(target) => {
                    if let Some(into) = drill_of(model, &target) {
                        intents.push(Intent::Drill(into.clone()));
                    }
                }
            }
        }
        (s, intents)
    }

    fn drillable(model: &LanesModel) -> Option<&widget_core::Drillable> {
        model.spec.0.drill.as_ref()
    }

    fn hover(state: &LanesState) -> Option<LaneTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &LanesState, hover: Option<LaneTarget>) -> LanesState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &LanesModel, _: &LanesLayout, _: &Option<LaneTarget>, rest: &widget_core::Rest<LaneTarget>) -> Option<LaneTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &LanesModel, state: &LanesState, layout: &LanesLayout) -> Option<LaneTarget> {
        if state.drag.as_ref().is_some_and(|d| d.moved) {
            return None;
        }
        state.list.pointed(&layout.rows(model))
    }

    fn scroll(state: &mut LanesState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
    }

    fn settle(model: &LanesModel, layout: &LanesLayout, state: &LanesState) -> LanesState {
        let order = state.order.clone().filter(|keys| {
            let now: Vec<&RowKey> = model.lanes.rows().iter().map(|r| &r.key).collect();
            keys.len() == now.len() && keys.iter().zip(&now).any(|(a, b)| a != *b) && keys.iter().all(|k| model.lanes.position(k).is_some())
        });
        LanesState { list: state.list.settled(&layout.rows(model)), order, ..state.clone() }
    }

    fn natural(model: &LanesModel, layout: &LanesLayout, _: &LanesState) -> Option<widget_core::natural::Natural> {
        (!crate::lanes::marks::says_nothing(model, layout)).then_some(layout.geo.natural)
    }

    fn drawn(model: &LanesModel, layout: &LanesLayout) -> Vec<Drawn> {
        let _ = model;
        let mut out = Vec::new();
        for p in layout.visible.iter().filter(|p| p.section.is_none()) {
            let subject: Arc<str> = p.key.0.clone();
            out.push(Drawn { subject: subject.clone(), fact: "name".into(), shown: p.name_shown });
            if p.art_unshown.is_some() {
                out.push(Drawn { subject: subject.clone(), fact: "art".into(), shown: Shown::Missing });
            }
            for t in p.done.iter().chain(&p.live).filter(|t| t.part == 0) {
                let fact = match &t.target {
                    LaneTarget::Run(_, s) => format!("run {s}"),
                    LaneTarget::Hole(_, s) => format!("hole {s}"),
                    _ => continue,
                };
                out.push(Drawn { subject: subject.clone(), fact, shown: t.shown });
            }
            if let Some(r) = &p.readout {
                out.push(Drawn { subject: subject, fact: "readout".into(), shown: r.shown });
            }
        }
        if let Some(d) = &layout.detail {
            let subject: Arc<str> = d.lane.0.clone();
            out.push(Drawn { subject: subject.clone(), fact: "peak".into(), shown: d.peak_shown });
            if let Some((_, _, shown, _)) = &d.ships {
                out.push(Drawn { subject, fact: "ships".into(), shown: *shown });
            }
        }
        if layout.legend_marks.ramp {
            out.extend(layout.legend.drawn().into_iter().map(|(fact, shown)| Drawn { subject: Arc::from(LEGEND), fact: fact.into(), shown }));
        }
        out
    }

    fn stops(_: &LanesModel, layout: &LanesLayout) -> Vec<(LaneTarget, Rect)> {
        layout.legend_marks.hits.iter().map(|(rect, id, _)| (LaneTarget::Legend(id.clone()), *rect)).collect()
    }

    fn tooltip(model: &LanesModel, layout: &LanesLayout, target: &LaneTarget, _: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }

    fn resting(model: &LanesModel, layout: &LanesLayout, _: &LanesState) -> Option<LaneTarget> {
        layout.visible.iter().map(|lane| LaneTarget::Lane(lane.key.clone())).find(|target| tooltip(model, layout, target).is_some())
    }

    fn details(model: &LanesModel, layout: &LanesLayout, state: &LanesState, shown: Option<&LaneTarget>, least: usize) -> Option<Tooltip> {
        let read = |target: &LaneTarget| tooltip(model, layout, target).filter(|tip| widget_core::details::docks(tip, least));
        let under = layout.hover.and(Self::pointed(model, state, layout)).filter(|target| matches!(target, LaneTarget::Run(..) | LaneTarget::Hole(..) | LaneTarget::Lane(_)));
        under.and_then(|target| tooltip(model, layout, &target)).or_else(|| shown.and_then(read)).or_else(|| Self::resting(model, layout, state).as_ref().and_then(read))
    }
}

fn reading_at(model: &LanesModel, layout: &LanesLayout, lane: &RowKey, hour: i32, label: &str, score: Option<&Score>) -> TipRow {
    if let Some(g) = facts::gap_at(model, hour) {
        let value = if g.kind.gives_reason() { TipValue::Text(format!("{}. {}", g.kind.label(), g.reason.as_str())) } else { TipValue::NotRecorded(g.reason.clone()) };
        return TipRow::new(label, value);
    }
    let idle = || TipRow::new(label, TipValue::Text(facts::IDLE.to_owned()));
    let Some(run) = layout.index.covering(model, lane, hour) else { return idle() };
    let tile = facts::tile(model, &run.tile);
    if matches!(&tile.said, facts::Said::Figure(f) if facts::idle(f.value())) {
        return idle();
    }
    if tile.hidden(&model.spec.0.hidden) {
        return TipRow::new(label, TipValue::Text(widget_core::legend_toggle::HIDDEN.to_owned()));
    }
    let mut row = tile.reading(label, &layout.legend, &model.spec.0.hidden, model.spec.0.scale.unit.as_deref());
    if let (Some(_), facts::Said::Category(Some(category), _)) = (score, &tile.said) {
        row.value = TipValue::Text(category.printed().to_owned());
    }
    row.value = scored(row.value, score);
    row
}

fn drill_of<'m>(model: &'m LanesModel, target: &LaneTarget) -> Option<&'m widget_core::drill::Into> {
    let lane = match target {
        LaneTarget::Lane(k) | LaneTarget::Readout(k) | LaneTarget::Run(k, _) | LaneTarget::Hole(k, _) => k,
        LaneTarget::Remove(_) | LaneTarget::Legend(_) => return None,
    };
    model.spec.0.drill.as_ref()?.part(lane.as_str())
}

fn scored(value: TipValue, score: Option<&Score>) -> TipValue {
    let Some(score) = score else { return value };
    let pair = crate::lanes::scores::pair(score);
    let sep = crate::lanes::scores::SEPARATOR;
    match value {
        TipValue::Figure(f) => TipValue::Text(format!("{f}{sep}{pair}")),
        TipValue::Text(t) => TipValue::Text(crate::lanes::scores::state_and_share(&t, score).unwrap_or_else(|| format!("{t}{sep}{pair}"))),
        TipValue::Partial { figure, reason, bound } => TipValue::Partial { figure: format!("{figure}{sep}{pair}"), reason, bound },
        other => other,
    }
}

fn crosshair(model: &LanesModel, layout: &LanesLayout, pointed: Option<&RowKey>, hour: i32, x: f32) -> Tooltip {
    let lanes: Vec<&crate::lanes::layout::PlacedLane> = layout.visible.iter().filter(|p| p.section.is_none()).collect();
    let row = |p: &crate::lanes::layout::PlacedLane| {
        let score = layout.scores.score_at(model, &p.key, hour);
        reading_at(model, layout, &p.key, hour, &facts::lane_name(model, p.index).drawn, score).art(facts::lane_art(model, p.index).cloned())
    };
    let lead = pointed.and_then(|k| lanes.iter().find(|p| &p.key == k)).or(lanes.first()).copied();
    let others: Vec<TipRow> = lanes.iter().filter(|p| lead.is_none_or(|l| l.key != p.key)).map(|p| row(p)).collect();
    let idle = |v: &TipValue| *v == TipValue::Text(facts::IDLE.to_owned());
    let mut shared: Vec<(TipValue, usize)> = Vec::new();
    for r in &others {
        match shared.iter_mut().find(|(v, _)| *v == r.value) {
            Some((_, n)) => *n += 1,
            None => shared.push((r.value.clone(), 1)),
        }
    }
    let alone = |v: &TipValue| shared.iter().any(|(s, n)| s == v && *n == 1);
    let mut rest: Vec<TipRow> = others.iter().filter(|r| alone(&r.value)).cloned().collect();
    rest.sort_by_key(|r| idle(&r.value));
    let more = rest.len().saturating_sub(layout.tip_lanes);
    rest.truncate(layout.tip_lanes);
    shared.retain(|(_, n)| *n > 1);
    shared.sort_by_key(|(v, n)| (idle(v), std::cmp::Reverse(*n)));
    rest.extend(shared.into_iter().map(|(v, n)| TipRow::new(format!("{n} {}", facts::OTHERS), v)));
    if let Some(first) = rest.first_mut() {
        first.divider = true;
    }
    let mut rows: Vec<TipRow> = lead.map(|p| row(p).strong()).into_iter().chain(rest).collect();
    if more > 0 {
        rows.push(TipRow::new(format!("{more} {}", widget_core::legend_toggle::MORE), TipValue::Text(String::new())).tone(widget_core::tooltip::Tone::Muted));
    }
    let g = &layout.geo;
    let top = pointed.and_then(|key| layout.lane_rect(model, key)).map_or(g.rows_top, |lane| lane.y0.clamp(g.rows_top, g.axis.y0));
    Tooltip::new(String::new(), Some(hour), rows, Rect::new(x, top, x + 1.0, g.axis.y0))
}

pub fn tooltip(model: &LanesModel, layout: &LanesLayout, target: &LaneTarget) -> Option<Tooltip> {
    if let LaneTarget::Remove(key) = target {
        let i = model.lanes.position(key)?;
        let rect = layout.lane_rect(model, key)?;
        return Some(Tooltip::new(format!("{} {}", marks::REMOVE, facts::lane_name(model, i).drawn), None, Vec::new(), rect));
    }
    if let LaneTarget::Legend(id) = target {
        return layout.legend_marks.tip(id);
    }
    if let (Some((hour, x)), LaneTarget::Run(..) | LaneTarget::Hole(..) | LaneTarget::Lane(_)) = (layout.hover, target) {
        return Some(crosshair(model, layout, target.lane(), hour, x));
    }
    let i = layout.rows(model).position(target)?;
    let lane = target.lane()?;
    let name = facts::lane_name(model, i);
    let label = VALUE;
    let mut rows = match target {
        LaneTarget::Run(_, start) => {
            let run = layout.index.starting(model, lane, *start)?;
            let mut rows = facts::tile(model, &run.tile).tips(label, &layout.legend, model.spec.0.scale.unit.as_deref());
            rows.push(facts::when(run.start, run.last(model.hour)));
            rows
        }
        LaneTarget::Hole(_, start) => {
            let runs: Vec<&Run> = layout.index.runs(model, lane).collect();
            let (a, b, why) = facts::uncovered(model, &runs).into_iter().find(|(a, ..)| a == start)?;
            match why {
                Some(g) => vec![TipRow::new(g.kind.label(), TipValue::Text(facts::gap_said(g, format_hour_span(a, b))))],
                None => vec![TipRow::new(label, TipValue::Text(facts::IDLE.to_owned())), facts::when(a, b)],
            }
        }
        LaneTarget::Lane(_) | LaneTarget::Readout(_) => vec![reading_at(model, layout, lane, model.hour, label, None)],
        LaneTarget::Remove(_) | LaneTarget::Legend(_) => return None,
    };
    if let Some(TextValue::Pending(reason)) = model.lanes.column(col::NAME).and_then(|c| model.lanes.get(i, c)).and_then(Cell::text) {
        rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.clone())));
    }
    if let Some(TextValue::Partial { reason, .. }) = model.lanes.column(col::NAME).and_then(|c| model.lanes.get(i, c)).and_then(Cell::text) {
        rows.insert(0, TipRow::new("Name", TipValue::NotRecorded(Reason::from(reason.as_str()))));
    }
    let anchor = layout.lane_rect(model, lane).unwrap_or(layout.geo.body);
    let named = layout.visible.iter().find(|placed| &placed.key == lane).and_then(|placed| placed.name.as_ref()).is_some_and(|(.., text, _)| !text.truncated && !text.glyphs.is_empty());
    Some(Tooltip { title_seen: named, ..Tooltip::new(name.drawn, Some(model.hour), rows, anchor).art(facts::lane_art(model, i).cloned()).shown_at(model.hour) }.told())
}
