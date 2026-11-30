use scene_marks::Rect;
use widget_core::date::format_date_time;
use widget_core::list::ListRules;
use widget_core::model::RowKey;
use widget_core::model::series::Point;
use widget_core::tooltip::{TipRow, TipValue, Tone, Tooltip};
use widget_core::{Button, Ctx, Family, Input, Intent, Nav, Out, Skeleton, TextValue};

use crate::layout::{self, ChartLayout, ChartState, ChartTarget, Drag, formatted, name_of};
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

    fn marks(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState, input: &Input<ChartTarget>, cx: &Ctx<'_>) -> (ChartState, Vec<Intent>) {
        reduce(model, layout, state, input, cx)
    }

    fn pointed(_: &TimeChartModel, state: &ChartState, _: &ChartLayout) -> Option<ChartTarget> {
        state.shown_hour().map(ChartTarget::Hour).or_else(|| state.over.clone().filter(|t| !matches!(t, ChartTarget::Hour(_))))
    }

    fn tooltip(model: &TimeChartModel, layout: &ChartLayout, target: &ChartTarget) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }
}

fn hours(model: &TimeChartModel, l: &ChartLayout) -> (i32, i32) {
    let o = model.series.origin();
    (o.saturating_add(l.window.0.floor() as i32), o.saturating_add(l.window.1.ceil() as i32))
}

fn clamp_window(model: &TimeChartModel, a: i32, z: i32, cx: &Ctx<'_>) -> Option<(i32, i32)> {
    let (first, last) = (model.series.origin(), model.hour());
    let min = i32::try_from(cx.styles.time_chart.min_zoom_count).unwrap_or(i32::MAX).max(1);
    let span = (z - a).max(min);
    if span >= last - first {
        return None;
    }
    let a = a.clamp(first, last - span);
    Some((a, a + span))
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
    let (_, v) = s.value_at(&key, hour)?;
    let who = name_of(model.name(&key)).spoken;
    Some(Intent::Announce(format!("{who}, {}: {}", format_date_time(hour), formatted(&v, model).spoken)))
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
                    let hours_moved = if l.px_per_hour > 0.0 { (dx / l.px_per_hour).round() as i32 } else { 0 };
                    s.zoom = clamp_window(model, d.window.0 - hours_moved, d.window.1 - hours_moved, cx).or(s.zoom);
                    s.drag = Some(Drag { moved: true, ..d });
                }
            }
            s.over = over.clone();
            if l.plot.contains(*at) {
                s.hover = Some(l.hour_at(at.x));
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
            s.drag = Some(Drag { x: at.x, window: s.zoom.unwrap_or_else(|| hours(model, l)), moved: false });
        }
        Input::Press { .. } => {}
        Input::Release { at, over, button: Button::Primary } => {
            let dragged = s.drag.take().is_some_and(|d| d.moved);
            match over {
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
                let (a, z) = s.zoom.unwrap_or_else(|| hours(model, l));
                let ratio = f64::from(cx.styles.time_chart.wheel_zoom_ratio);
                let factor = if delta.y > 0.0 { ratio } else { ratio.recip() };
                let pivot = l.hour_at(at.x);
                let na = f64::from(pivot) - f64::from(pivot - a) * factor;
                let nz = f64::from(pivot) + f64::from(z - pivot) * factor;
                s.zoom = clamp_window(model, na.round() as i32, nz.round() as i32, cx);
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
                let Some((_, v)) = s.value_at(&line.key, *h) else { continue };
                let f = formatted(&v, model);
                let mut row = TipRow::new(name_of(model.name(&line.key)).drawn, TipValue::of(&f)).swatch(model.paint(&line.key));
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
            let rows = vec![TipRow::new(model.spec().measure.to_string(), TipValue::of(&f)).swatch(model.paint(k))];
            Some(Tooltip { title: name_of(model.name(k)).drawn, hour: Some(hour), rows, note: None, anchor: l.plot })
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
