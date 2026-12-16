use scene_marks::{Point, Rect};
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Nav, Out, Previous};

use crate::facts::{self, STARTED, said};
use crate::layout::{self, TimelineLayout, TimelineState, TimelineTarget};
use crate::marks;
use crate::model::{TimelineModel, detail_of, end_of, opens_of, start_of};
use crate::window::{self, Zoom};

pub struct Timeline;

impl Family for Timeline {
    type Model = TimelineModel;
    type State = TimelineState;
    type Layout = TimelineLayout;
    type Target = TimelineTarget;
    type Hover = Option<TimelineTarget>;

    fn layout(model: &TimelineModel, next: Option<&TimelineModel>, state: &TimelineState, body: Rect, cx: &Ctx<'_>) -> TimelineLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &TimelineModel, next: Option<&TimelineModel>, state: &TimelineState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Timeline>) -> TimelineLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &TimelineModel, layout: &TimelineLayout, state: &TimelineState, cx: &Ctx<'_>, out: &mut Out<TimelineTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &TimelineModel, layout: &TimelineLayout, state: &TimelineState, input: &Input<TimelineTarget>, cx: &Ctx<'_>) -> (TimelineState, Vec<Intent>) {
        if let Input::Key { nav: nav @ (Nav::Left | Nav::Right), .. } = input
            && let Some(target) = stepped(model, layout, state, *nav == Nav::Right)
        {
            let mut next = state.clone();
            if let Some(hour) = run_start(model, &target) {
                let w = window::shown(model, state.zoom.as_ref(), layout.room);
                if state.zoom.is_some() && (hour < w.start || hour >= w.end) {
                    let lead = (w.hours() as f32 * cx.styles.timeline.pan_ratio).round() as i32;
                    next.zoom = panned(model, layout, state, hour - w.start - lead);
                }
            }
            next.list.focus = Some(target);
            next.list.keyboard = true;
            return (next, Vec::new());
        }
        match input {
            Input::Wheel { at, delta, .. } if over_axis(layout, *at) => {
                let zoom = zoomed(model, layout, state, *at, *delta, cx);
                return (TimelineState { zoom, ..state.clone() }, Vec::new());
            }
            Input::Key { nav: nav @ (Nav::Left | Nav::Right), .. } if state.zoom.is_some() => {
                let st = &cx.styles.timeline;
                let by = (window::shown(model, state.zoom.as_ref(), layout.room).hours() as f32 * st.pan_ratio).round() as i32;
                let by = if *nav == Nav::Left { -by.max(1) } else { by.max(1) };
                return (TimelineState { zoom: panned(model, layout, state, by), ..state.clone() }, Vec::new());
            }
            _ => {}
        }
        let (list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        let mut next = TimelineState { list, ..state.clone() };
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(TimelineTarget::Gap(..) | TimelineTarget::Blank(..)) => {}
                ListEvent::Activate(TimelineTarget::Legend(id)) if widget_core::legend_toggle::is_more(id.as_str()) => next.legend_open = !next.legend_open,
                ListEvent::Activate(TimelineTarget::Legend(id)) => {
                    let ids = layout.legend.as_ref().map(|(_, entries, _)| widget_core::legend_toggle::ids(entries)).unwrap_or_default();
                    intents.extend(widget_core::legend_toggle::intent(&model.spec.0.hidden, &ids, id.as_str()));
                }
                ListEvent::Activate(TimelineTarget::Toggle(lane)) => {
                    toggle(model, layout.every, &mut next, &lane);
                }
                ListEvent::Activate(target @ (TimelineTarget::Lane(_) | TimelineTarget::Run(..))) => {
                    let lane = target.lane();
                    if let Some((endpoint, subject)) = model.lanes.row(lane).and_then(detail_of).filter(|(endpoint, _)| cx.offers(endpoint)) {
                        intents.push(Intent::OpenDetail(widget_core::family::Open::new(endpoint, subject)));
                    } else if matches!(target, TimelineTarget::Lane(_)) {
                        toggle(model, layout.every, &mut next, lane);
                    }
                }
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
            }
        }
        (next, intents)
    }

    fn hover(state: &TimelineState) -> Option<TimelineTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &TimelineState, hover: Option<TimelineTarget>) -> TimelineState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &TimelineModel, _: &TimelineLayout, _: &Option<TimelineTarget>, rest: &widget_core::Rest<TimelineTarget>) -> Option<TimelineTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn wheels(layout: &TimelineLayout, at: Point) -> bool {
        over_axis(layout, at)
    }

    fn pointed(model: &TimelineModel, state: &TimelineState, layout: &TimelineLayout) -> Option<TimelineTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn scroll(state: &mut TimelineState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
    }

    fn expanded(state: &mut TimelineState, on: bool) -> bool {
        if !on {
            state.shut.clear();
        }
        std::mem::replace(&mut state.expanded, on) != on
    }

    fn settle(model: &TimelineModel, layout: &TimelineLayout, state: &TimelineState) -> TimelineState {
        let flipped = state.flipped.iter().filter(|k| model.lanes.row(k).is_some_and(|r| opens_of(r).is_some())).cloned().collect();
        let shut = state.shut.iter().filter(|k| model.lanes.row(k).is_some_and(|r| opens_of(r).is_some())).cloned().collect();
        TimelineState { list: state.list.settled(&layout.rows(model)), zoom: window::settled(model, state.zoom.as_ref(), layout.room), flipped, legend_open: state.legend_open, expanded: state.expanded, shut }
    }

    fn says_nothing(_: &TimelineModel, layout: &TimelineLayout) -> bool {
        layout.empty.is_some()
    }

    fn natural(_: &TimelineModel, layout: &TimelineLayout, _: &TimelineState) -> Option<widget_core::natural::Natural> {
        layout.empty.is_none().then_some(layout.natural)
    }

    fn drawn(_model: &TimelineModel, layout: &TimelineLayout) -> Vec<Drawn> {
        layout.drawn()
    }

    fn stops(_: &TimelineModel, layout: &TimelineLayout) -> Vec<(TimelineTarget, Rect)> {
        layout.legend_stops.clone()
    }

    fn tooltip(model: &TimelineModel, layout: &TimelineLayout, target: &TimelineTarget, posed: Option<Rect>) -> Option<Tooltip> {
        let mut tip = tooltip(model, layout, target)?;
        if let (Some(r), TimelineTarget::Run(..) | TimelineTarget::Gap(..) | TimelineTarget::Blank(..)) = (posed, target) {
            tip.anchor = Rect::new(r.x0, tip.anchor.y0, r.x1, tip.anchor.y1);
        }
        Some(tip)
    }

    fn resting(model: &TimelineModel, layout: &TimelineLayout, _: &TimelineState) -> Option<TimelineTarget> {
        layout.placed.iter().map(|p| TimelineTarget::Lane(p.key.clone())).find(|target| tooltip(model, layout, target).is_some())
    }
}

fn run_start(model: &TimelineModel, target: &TimelineTarget) -> Option<i32> {
    let TimelineTarget::Run(_, run) = target else { return None };
    model.runs.row(run).and_then(start_of).and_then(|h| i32::try_from(h).ok())
}

fn stepped(model: &TimelineModel, layout: &TimelineLayout, state: &TimelineState, right: bool) -> Option<TimelineTarget> {
    let focus = state.list.focus.as_ref()?;
    let lane = focus.lane();
    let all = window::full(model, layout.room);
    let now = i64::from(model.hour.saturating_add(1));
    let runs: Vec<&widget_core::model::RowKey> = layout
        .index
        .runs(lane)
        .iter()
        .filter(|k| model.runs.row(k).is_some_and(|r| start_of(r).is_some_and(|s| s < i64::from(all.end)) && end_of(r).map_or(now, |e| e.saturating_add(1)) > i64::from(all.start)))
        .collect();
    let run = |k: &widget_core::model::RowKey| TimelineTarget::Run(lane.clone(), k.clone());
    match focus {
        TimelineTarget::Lane(_) if right => runs.first().map(|k| run(k)),
        TimelineTarget::Run(_, r) => {
            let at = runs.iter().position(|k| *k == r)?;
            match (right, at) {
                (true, _) => Some(runs.get(at + 1).map_or_else(|| focus.clone(), |k| run(k))),
                (false, 0) => Some(TimelineTarget::Lane(lane.clone())),
                (false, _) => runs.get(at - 1).map(|k| run(k)),
            }
        }
        _ => None,
    }
}

fn toggle(model: &TimelineModel, every: bool, state: &mut TimelineState, lane: &widget_core::model::RowKey) {
    if !model.lanes.row(lane).is_some_and(|r| opens_of(r).is_some()) {
        return;
    }
    let keys = if every { &mut state.shut } else { &mut state.flipped };
    match keys.iter().position(|k| k == lane) {
        Some(i) => {
            keys.remove(i);
        }
        None => keys.push(lane.clone()),
    }
}

fn over_axis(l: &TimelineLayout, at: Point) -> bool {
    l.geo.axis.contains(at) && at.x >= l.geo.plot.0 && at.x <= l.geo.plot.1
}

fn zoomed(model: &TimelineModel, l: &TimelineLayout, state: &TimelineState, at: Point, delta: Point, cx: &Ctx<'_>) -> Option<Zoom> {
    let st = &cx.styles.timeline;
    let all = window::full(model, l.room);
    let w = window::shown(model, state.zoom.as_ref(), l.room);
    if delta.y == 0.0 {
        if delta.x == 0.0 {
            return state.zoom;
        }
        let per = window::hours_px(w, l.geo.plot);
        let by = if per > 0.0 { (f64::from(delta.x) / per).round() as i32 } else { 0 };
        return panned(model, l, state, by);
    }
    let factor = if delta.y > 0.0 { st.zoom_step } else { st.zoom_step.recip() };
    let floor = i32::try_from(st.zoom_min_hours).unwrap_or(i32::MAX).min(all.hours());
    let span = ((w.hours() as f32 * factor).round() as i32).clamp(floor.max(1), all.hours().max(1));
    if span >= all.hours() {
        return None;
    }
    let pivot = window::hour_at(w, l.geo.plot, at.x);
    let left = (f64::from(pivot - w.start) * f64::from(span) / f64::from(w.hours().max(1))).round() as i32;
    let start = (pivot - left).clamp(all.start, all.end - span);
    let end = start + span;
    Some(Zoom { span, end: (end < all.end).then_some(end) })
}

fn panned(model: &TimelineModel, l: &TimelineLayout, state: &TimelineState, by: i32) -> Option<Zoom> {
    let all = window::full(model, l.room);
    let w = window::shown(model, state.zoom.as_ref(), l.room);
    if w.hours() >= all.hours() {
        return None;
    }
    let start = (w.start.saturating_add(by)).clamp(all.start, all.end - w.hours());
    let end = start + w.hours();
    Some(Zoom { span: w.hours(), end: (end < all.end).then_some(end) })
}

pub const ONGOING_SINCE: &str = "Ongoing since";

fn lane_seen(p: &layout::Placed) -> widget_core::tooltip::Seen {
    let (titled, sub) = drawn_whole(p);
    let mut seen = widget_core::tooltip::Seen::new();
    if titled {
        seen.shows(widget_core::tooltip::Of::name(), p.spoken.0.clone());
    }
    if let Some(sub) = sub {
        seen.shows(widget_core::tooltip::Of::field(facts::FACT_DETAIL), sub);
    }
    seen
}

fn drawn_whole(p: &layout::Placed) -> (bool, Option<&str>) {
    let mut whole_since = true;
    let mut drawn: Vec<(&str, bool)> = Vec::new();
    for m in &p.head {
        match m {
            layout::Mark::Text { text, .. } => whole_since &= !text.truncated,
            layout::Mark::Shown { fact, shown, .. } => {
                drawn.push((fact.as_str(), whole_since && *shown == widget_core::Shown::Exact));
                whole_since = true;
            }
            _ => {}
        }
    }
    let whole = |fact: &str| drawn.iter().any(|&(f, whole)| f == fact && whole);
    let titled = whole("name") && drawn.iter().all(|&(f, whole)| f != "pair" || whole);
    (titled, whole("sub").then_some(p.spoken.1.as_str()))
}

pub fn tooltip(model: &TimelineModel, l: &TimelineLayout, target: &TimelineTarget) -> Option<Tooltip> {
    if let TimelineTarget::Legend(id) = target {
        return l.legend.as_ref().and_then(|(rect, entries, _)| widget_core::paint::legend_tip(entries, id.as_str(), l.legend_stops.iter().find(|(t, _)| t == target).map_or(*rect, |(_, r)| *r)));
    }
    let i = model.lanes.position(target.lane())?;
    let line = l.line_of(target.lane(), model)?;
    let mut lane = facts::lane(&model.lanes, i);
    lane.unshown = l.placed(target.lane()).map(|p| p.unshown.clone()).unwrap_or_default();
    let band = l.lane_rect(line);
    let art = lane.flag.or(lane.icon);
    match target {
        TimelineTarget::Toggle(_) | TimelineTarget::Legend(_) => None,
        TimelineTarget::Blank(key, first) => {
            let (from, to) = l.blank(model, key, *first)?;
            let status = lane.blank?;
            let anchor = Rect::new(l.x(from).max(l.geo.plot.0), band.y0, l.x(to).min(l.geo.plot.1).max(l.x(from)), band.y1);
            Some(Tooltip::new(lane.title(), None, Vec::new(), anchor).sub(Some(facts::blank_said(status, (from, to), model.hour))).pictures(art, lane.pair_flag))
        }
        TimelineTarget::Gap(_, first) => {
            let g = model.spec.0.gaps.iter().find(|g| g.kind.is_gap() && g.first == *first).map(|g| facts::gap(g, model.hour))?;
            let anchor = Rect::new(l.x(g.first).max(l.geo.plot.0), band.y0, l.x(g.last.saturating_add(1)).min(l.geo.plot.1).max(l.x(g.first)), band.y1);
            Some(Tooltip::new(lane.title(), None, vec![g.tip()], anchor).pictures(art, lane.pair_flag))
        }
        TimelineTarget::Run(_, run) => {
            let row = model.runs.row(run)?;
            let f = facts::run(model, row)?;
            let (title, named) = f.titled(&lane);
            let in_detail = !named && f.label.is_some() && f.label == lane.sub_name;
            let end = f.end.map_or(model.hour.saturating_add(1), |e| e.saturating_add(1));
            let anchor = Rect::new(l.x(f.start).max(l.geo.plot.0), band.y0, l.x(end).min(l.geo.plot.1).max(l.x(f.start)), band.y1);
            let mut rows = f.tip_rows(&lane, named, model.hour);
            if let Some(paint) = f.paint
                && let Some(entry) = model.spec.0.legend.iter().find(|e| e.paint == Some(paint))
                && let Some(name) = entry.label.text()
                && let Some(row) = rows.iter_mut().find(|r| matches!(&r.value, TipValue::Text(v) if v == name.as_str()))
            {
                row.swatch = l.swatch(paint);
            }
            let tip = Tooltip::new(title, None, rows, anchor).sub(Some(f.span()));
            let tip = if named { tip.pictures(lane.flag.or(f.icon).or(lane.icon), lane.pair_flag) } else { tip.art(f.icon.cloned()) };
            Some(match l.placed(target.lane()) {
                Some(p) => {
                    let mut seen = lane_seen(p);
                    if in_detail && drawn_whole(p).1.is_some() {
                        seen.shows(widget_core::tooltip::Of::name(), tip.title.clone());
                    }
                    tip.beyond(&seen)
                }
                None => tip,
            })
        }
        TimelineTarget::Lane(key) => {
            let title = lane.title();
            let titled = |v: &TipValue| matches!(v, TipValue::Text(s) | TipValue::Figure(s) if *s == title);
            let mut rows: Vec<TipRow> = lane.tip_rows().into_iter().filter(|r| !(r.label == facts::DETAIL && titled(&r.value))).collect();
            let runs: Vec<facts::RunFacts<'_>> = l.index.runs(key).iter().filter_map(|k| model.runs.row(k).and_then(|r| facts::run(model, r))).collect();
            let first = runs.iter().map(|f| f.start).min();
            let last = if runs.iter().any(facts::RunFacts::ongoing) { None } else { runs.iter().filter_map(|f| f.end).max() };
            if let [one] = runs.as_slice() {
                rows.extend(one.tip_rows(&lane, true, model.hour).into_iter().filter(|r| r.label == facts::DURATION));
            }
            for f in runs.iter().filter(|f| f.ongoing()) {
                let in_detail = f.label.is_some() && f.label == lane.sub_name;
                let label = f.label_said().map(|s| s.drawn).filter(|name| !name.is_empty() && name != &title && !in_detail);
                let began = said(&f.began(), STARTED);
                let value = match TipValue::of(&began) {
                    TipValue::Figure(_) if lane.sub.is_some() && lane.names_day(f.start) => continue,
                    TipValue::Figure(e) if label.is_some() => TipValue::Text(format!("{ONGOING_SINCE} {e}")),
                    other => other,
                };
                rows.push(TipRow::new(label.as_deref().unwrap_or(ONGOING_SINCE), value));
            }
            let placed = l.placed(key);
            let dated = |start: i32| placed.and_then(|p| drawn_whole(p).1).is_some() && lane.names_day(start) && last.is_none_or(|last| lane.names_day(last));
            let span = first.filter(|&start| (runs.len() > 1 || last.is_some()) && !dated(start)).map(|start| facts::span_said(start, last));
            let tip = Tooltip::new(title, None, rows, band).sub(span).pictures(art, lane.pair_flag);
            Some(match l.placed(key) {
                Some(p) => tip.beyond(&lane_seen(p)),
                None => tip,
            })
        }
    }
}
