use scene_marks::Rect;
use widget_core::date::format_date_time;
use widget_core::list::ListRules;
use widget_core::model::RowKey;
use widget_core::model::series::Point;
use widget_core::tooltip::{TipRow, TipValue, Tone, Tooltip};
use widget_core::{Button, Ctx, Family, Input, Intent, Nav, Out, Previous, Skeleton, TextValue};

use crate::layout::{self, ChartLayout, ChartState, ChartTarget, Drag, Zoom, formatted, name_of};
use crate::marks;
use crate::model::{TimeChartModel, col};

pub struct TimeChart;

impl Family for TimeChart {
    type Model = TimeChartModel;
    type State = ChartState;
    type Layout = ChartLayout;
    type Target = ChartTarget;

    const SKELETON: Skeleton = Skeleton::Lines;

    fn layout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>) -> ChartLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, TimeChart>) -> ChartLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState, input: &Input<ChartTarget>, cx: &Ctx<'_>) -> (ChartState, Vec<Intent>) {
        reduce(model, layout, state, input, cx)
    }

    fn pointed(_: &TimeChartModel, state: &ChartState, _: &ChartLayout) -> Option<ChartTarget> {
        let gap = state.over.clone().filter(|t| matches!(t, ChartTarget::Gap(_)) && state.pinned.is_none());
        gap.or_else(|| state.shown_hour().map(ChartTarget::Hour)).or_else(|| state.over.clone().filter(|t| !matches!(t, ChartTarget::Hour(_))))
    }

    fn tooltip(model: &TimeChartModel, layout: &ChartLayout, target: &ChartTarget) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }

    fn drawn(_: &TimeChartModel, layout: &ChartLayout) -> Vec<widget_core::Drawn> {
        use widget_core::model::Reading;
        use widget_core::value::Bound;
        let shown = |r: &Reading| match r {
            Reading::Value { bound: None, .. } => widget_core::Shown::Exact,
            Reading::Value { bound: Some(Bound::Partial), .. } => widget_core::Shown::Partial,
            Reading::Value { bound: Some(Bound::AtLeast), .. } => widget_core::Shown::AtLeast,
            Reading::Gap { .. } => widget_core::Shown::Missing,
        };
        let lines = layout.lines.iter().map(|l| widget_core::Drawn { subject: l.key.0.clone(), fact: "value".into(), shown: l.last.as_ref().map_or(widget_core::Shown::Missing, |p| shown(&p.reading)) });
        let gaps = layout.gaps.iter().map(|g| widget_core::Drawn { subject: g.key.0.clone(), fact: "gap".into(), shown: widget_core::Shown::Missing });
        lines.chain(gaps).collect()
    }
}

fn hours(model: &TimeChartModel, l: &ChartLayout) -> (i32, i32) {
    let o = model.series.origin();
    (o.saturating_add(l.window.0.floor() as i32), o.saturating_add(l.window.1.ceil() as i32))
}

fn zoom_to(model: &TimeChartModel, a: f64, span: f64, cx: &Ctx<'_>) -> Zoom {
    let (first, last) = (i64::from(model.series.origin()), i64::from(model.hour()));
    let total = (last - first).max(1);
    let min = i64::from(cx.styles.time_chart.min_zoom_count).clamp(1, total);
    let span = (span.round() as i64).clamp(min, total);
    if span >= total {
        return Zoom::Whole;
    }
    let a = (a.round() as i64).clamp(first, last - span);
    let at = |h: i64| i32::try_from(h).unwrap_or(i32::MAX);
    Zoom::Window(at(a), at(a + span))
}

fn shown(model: &TimeChartModel, l: &ChartLayout, zoom: Option<Zoom>) -> (i32, i32) {
    match zoom {
        Some(Zoom::Window(a, z)) => (a, z),
        Some(Zoom::Whole) => (model.series.origin(), model.hour()),
        None => hours(model, l),
    }
}

fn gap_hours(model: &TimeChartModel, key: &RowKey) -> Option<(i32, i32)> {
    model.gap_spans().into_iter().find(|g| &g.key == key).map(|g| (g.first, g.last.unwrap_or(model.hour()).min(model.hour())))
}

fn change(model: &TimeChartModel, line: Option<&RowKey>, hour: i32, forward: bool) -> Option<i32> {
    let s = &model.series;
    let at = s.offset(hour)?;
    let pick = |h: &widget_core::model::series::History| -> Option<Point> { if forward { h.after(at) } else { h.before(at) } };
    let found = s.lines().iter().filter(|l| line.is_none_or(|k| &l.key == k)).filter_map(|l| pick(&l.history)).map(|p| p.at);
    let best = if forward { found.min() } else { found.max() }?;
    Some(s.hour_of(u64::from(best)))
}

fn first_reading(model: &TimeChartModel, line: Option<&RowKey>) -> Option<i32> {
    let s = &model.series;
    let found = s.lines().iter().filter(|l| line.is_none_or(|k| &l.key == k)).filter_map(|l| l.history.at(0).or_else(|| l.history.after(0))).map(|p| p.at).min()?;
    Some(s.hour_of(u64::from(found)))
}

fn announce(model: &TimeChartModel, line: Option<&RowKey>, hour: i32) -> Option<Intent> {
    let s = &model.series;
    let key = line.cloned().or_else(|| s.lines().first().map(|l| l.key.clone()))?;
    let (at, v) = s.value_at(&key, hour)?;
    let who = name_of(model.name(&key)).spoken;
    Some(Intent::Announce(format!("{who}, {}: {}", format_date_time(at), formatted(&v, model).spoken)))
}

pub fn reduce(model: &TimeChartModel, l: &ChartLayout, state: &ChartState, input: &Input<ChartTarget>, cx: &Ctx<'_>) -> (ChartState, Vec<Intent>) {
    let mut s = state.clone();
    let mut intents = Vec::new();
    let rules = ListRules::of(cx);
    match input {
        Input::Move { at, over } => {
            if let Some(d) = s.drag {
                let dx = at.x - d.x;
                if dx.abs() >= rules.click_slop || d.moved {
                    let hours_moved = if l.px_per_hour > 0.0 { f64::from(dx / l.px_per_hour) } else { 0.0 };
                    s.zoom = Some(zoom_to(model, f64::from(d.window.0) - hours_moved, f64::from(d.window.1 - d.window.0), cx));
                    s.drag = Some(Drag { moved: true, ..d });
                }
            }
            s.over = over.clone();
            if l.plot.contains(*at) {
                let h = l.hour_at(at.x);
                let gap = over.as_ref().and_then(|t| if let ChartTarget::Gap(k) = t { gap_hours(model, k) } else { None });
                s.hover = Some(gap.map_or(h, |(a, z)| h.clamp(a, z.max(a))));
                s.pointer_y = Some(at.y);
            } else {
                s.hover = None;
                s.pointer_y = None;
            }
        }
        Input::Leave => {
            s.hover = None;
            s.pointer_y = None;
            s.over = None;
            s.drag = None;
        }
        Input::Press { at, button: Button::Primary, .. } if l.plot.contains(*at) => {
            s.drag = Some(Drag { x: at.x, window: shown(model, l, s.zoom), moved: false });
        }
        Input::Press { .. } => {}
        Input::Release { at, over, button: Button::Primary } => {
            let dragged = s.drag.take().is_some_and(|d| d.moved);
            match over {
                Some(ChartTarget::LegendMore) => s.legend_from = l.legend_next,
                Some(ChartTarget::Legend(k) | ChartTarget::Label(k)) => {
                    s.focus = if s.focus.as_ref() == Some(k) { None } else { Some(k.clone()) };
                }
                Some(ChartTarget::Marker(k)) => {
                    let t = &model.markers;
                    if let (Some(i), Some(c)) = (t.position(k), t.column(col::HOUR))
                        && let Some(h) = t.get(i, c).and_then(|cell| cell.int()).and_then(|h| i32::try_from(h).ok())
                    {
                        intents.push(Intent::Seek { hour: h });
                    }
                }
                _ if !dragged && l.plot.contains(*at) => {
                    let h = l.hour_at(at.x);
                    s.pinned = if s.pinned == Some(h) { None } else { Some(h) };
                }
                _ => {}
            }
        }
        Input::Release { .. } => {}
        Input::Wheel { at, delta } => {
            if delta.y != 0.0 && l.plot.contains(*at) {
                let (a, z) = shown(model, l, s.zoom);
                let ratio = f64::from(cx.styles.time_chart.wheel_zoom_ratio);
                let factor = if delta.y > 0.0 { ratio } else { ratio.recip() };
                let pivot = f64::from(l.hour_at(at.x));
                let (a, z) = (f64::from(a), f64::from(z));
                let total = (f64::from(model.hour()) - f64::from(model.series.origin())).max(1.0);
                let min = f64::from(cx.styles.time_chart.min_zoom_count).clamp(1.0, total);
                let old = (z - a).max(1.0);
                let span = (old * factor).round().clamp(min, total);
                s.zoom = Some(zoom_to(model, pivot - (pivot - a) * span / old, span, cx));
            }
        }
        Input::Key { nav, .. } => {
            let line = s.line.clone();
            let from = s.cursor.unwrap_or(l.hour);
            let first = model.series.origin();
            match nav {
                Nav::Left | Nav::Right => {
                    if let Some(h) = change(model, line.as_ref(), from, *nav == Nav::Right) {
                        s.cursor = Some(h);
                    }
                }
                Nav::Home => s.cursor = first_reading(model, line.as_ref()).or(Some(first)),
                Nav::End => s.cursor = Some(l.hour),
                Nav::Up | Nav::Down => {
                    let keys: Vec<&RowKey> = model.series.lines().iter().map(|x| &x.key).collect();
                    if !keys.is_empty() {
                        let at = line.as_ref().and_then(|k| keys.iter().position(|x| *x == k));
                        let n = keys.len();
                        let i = match (at, *nav == Nav::Down) {
                            (None, _) => 0,
                            (Some(i), true) => (i + 1) % n,
                            (Some(i), false) => (i + n - 1) % n,
                        };
                        s.line = Some(keys[i].clone());
                        s.cursor.get_or_insert(from);
                    }
                }
                Nav::Activate | Nav::Pin => s.pinned = if s.pinned.is_some() { None } else { s.cursor.or(s.hover) },
                Nav::Escape => {
                    s.pinned = None;
                    s.cursor = None;
                    s.line = None;
                    s.focus = None;
                    s.zoom = None;
                }
                _ => {}
            }
            let moved = s.cursor != state.cursor || s.line != state.line;
            if moved
                && let Some(h) = s.cursor
                && let Some(a) = announce(model, s.line.as_ref(), h)
            {
                intents.push(a);
            }
        }
        Input::Focus { on } => {
            s.focused = *on;
            if !on {
                s.cursor = None;
            }
        }
    }
    (s, intents)
}

pub fn tooltip(model: &TimeChartModel, l: &ChartLayout, target: &ChartTarget) -> Option<Tooltip> {
    let s = &model.series;
    match target {
        ChartTarget::Hour(h) => {
            let mut rows = Vec::new();
            let nearest = l.hover.as_ref().and_then(|x| x.nearest.clone());
            for line in s.lines() {
                let Some((at, v)) = s.value_at(&line.key, *h) else { continue };
                let f = formatted(&v, model);
                let mut row = TipRow::new(name_of(model.name(&line.key)).drawn, TipValue::of(&f)).swatch(model.paint(&line.key)).at(at);
                if nearest.as_ref() == Some(&line.key) {
                    row = row.tone(Tone::Positive);
                }
                rows.push(row);
            }
            let px = l.hover.as_ref().map_or(l.plot.x1, |x| x.px);
            Some(Tooltip { title: format_date_time(*h), hour: Some(*h), rows, note: None, anchor: Rect::new(px, l.plot.y0, px + 1.0, l.plot.y1) })
        }
        ChartTarget::Legend(k) | ChartTarget::Label(k) => {
            let p = s.line(k)?.history.last()?;
            let hour = s.hour_of(u64::from(p.at));
            let f = formatted(&s.value(&p.reading), model);
            let rows = vec![TipRow::new(model.spec().measure.to_string(), TipValue::of(&f)).swatch(model.paint(k)).at(hour)];
            Some(Tooltip { title: name_of(model.name(k)).drawn, hour: Some(hour), rows, note: None, anchor: l.plot })
        }
        ChartTarget::LegendMore => None,
        ChartTarget::Gap(k) => {
            let g = model.gap_spans().into_iter().find(|g| &g.key == k)?;
            let last = g.last.unwrap_or(model.hour()).min(model.hour());
            let reason = widget_core::value::Reason::new(g.reason.clone()).ok()?;
            let f = formatted(&widget_core::Value::NotRecorded(reason), model);
            let rows = vec![TipRow::new(model.spec().measure.to_string(), TipValue::of(&f)).at(g.first)];
            let anchor = l.gaps.iter().find(|p| &p.key == k).map_or(l.plot, |p| Rect::new(l.to_px(p.x0), l.plot.y0, l.to_px(p.x1), l.plot.y1));
            Some(Tooltip { title: widget_core::date::format_date_range(g.first, last), hour: Some(g.first), rows, note: Some(g.reason), anchor })
        }
        ChartTarget::Marker(k) => {
            let t = &model.markers;
            let i = t.position(k)?;
            let text = |c: &str| t.column(c).and_then(|c| t.get(i, c)).and_then(|cell| cell.text()).and_then(TextValue::text).map(|x| x.as_str().to_owned());
            let hour = t.column(col::HOUR).and_then(|c| t.get(i, c)).and_then(|cell| cell.int()).and_then(|h| i32::try_from(h).ok());
            let anchor = l.markers.iter().find(|m| &m.key == k).map_or(l.marker_lane, |m| m.hit);
            Some(Tooltip { title: text(col::TITLE).unwrap_or_default(), hour, rows: Vec::new(), note: text(col::DETAIL), anchor })
        }
    }
}
