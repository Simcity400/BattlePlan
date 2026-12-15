use std::sync::Arc;

use scene_marks::{Point as Point2, Rect};
use widget_core::list::ListRules;
use widget_core::model::RowKey;
use widget_core::fixed::Ratio;
use widget_core::format::format_share_ratio;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Button, Ctx, Family, Fixed, Hit, Input, Intent, Nav, Out, Previous, TextValue, Value};

use crate::facts::{Said, formatted, said_at, said_hovered, said_last};
use crate::layout::{self, ChartLayout, ChartState, ChartTarget, Drag, Exactly, Zoom};
use crate::marks;
use crate::model::{Answer, Composition, Form, Role, TimeChartModel, col};
use widget_core::model::Paint;

const HOUR_STEP: &str = "h:";
use crate::months::{self, MonthsPlace};

pub struct TimeChart;

fn missing_year(model: &TimeChartModel, state: &ChartState) -> Option<i32> {
    state.root.filter(|year| !years_of(model).contains(year))
}

impl Family for TimeChart {
    type Model = TimeChartModel;
    type State = ChartState;
    type Layout = ChartLayout;
    type Target = ChartTarget;
    type Hover = (Option<ChartTarget>, Option<i32>, Option<f32>, Option<f32>);

    const FADES_IN_PLAY: bool = false;

    fn played(state: &mut ChartState, hour: Option<i32>) -> bool {
        let changed = state.playback != hour;
        state.playback = hour;
        changed
    }

    fn layout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>) -> ChartLayout {
        let tidy = tidied(model, state);
        layout::layout(model, next, tidy.as_ref().unwrap_or(state), body, cx)
    }

    fn relayout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, TimeChart>) -> ChartLayout {
        let tidy = tidied(model, state);
        layout::relayout(model, next, tidy.as_ref().unwrap_or(state), body, cx, previous)
    }

    fn says_nothing(model: &TimeChartModel, layout: &ChartLayout) -> bool {
        Self::empty(model, layout) || marks::says_nothing(layout)
    }

    fn natural(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState) -> Option<widget_core::natural::Natural> {
        (missing_year(model, state).is_none() && !marks::says_nothing(layout)).then_some(widget_core::natural::Natural::chart(layout.max_aspect))
    }

    fn marks(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState, cx: &Ctx<'_>, out: &mut Out<ChartTarget>) {
        if let Some(year) = missing_year(model, state) {
            let text = format!("{year} {}", months::NOT_IN_RECORDING);
            let said = widget_core::states::Nothing { said: Some(&text), pick: None, ranked: false };
            widget_core::states::nothing("time-chart", model.hour(), &said, layout.body, cx, out);
            return;
        }
        marks::marks(model, layout, cx, out);
    }

    fn reduce(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState, input: &Input<ChartTarget>, cx: &Ctx<'_>) -> (ChartState, Vec<Intent>) {
        reduce(model, layout, state, input, cx)
    }

    fn wheels(layout: &ChartLayout, at: Point2) -> bool {
        in_plot(layout, at)
    }

    fn pointed(_: &TimeChartModel, state: &ChartState, layout: &ChartLayout) -> Option<ChartTarget> {
        let shown = state.pointed();
        if layout.months.is_some() {
            return shown;
        }
        match (&shown, &layout.hover, layout.pointer) {
            (Some(ChartTarget::Hour(_)), Some(h), Some(px)) if state.pointer_x == Some(px) && holds(layout, h.at) => Some(ChartTarget::Hour(h.hour)),
            _ => shown,
        }
    }

    fn hover(state: &ChartState) -> Self::Hover {
        (state.over.clone(), state.hover, state.pointer_x, state.pointer_y)
    }

    fn hovered(state: &ChartState, (over, hover, pointer_x, pointer_y): Self::Hover) -> ChartState {
        ChartState { over, hover, pointer_x, pointer_y, ..state.clone() }
    }

    fn rest(model: &TimeChartModel, layout: &ChartLayout, _: &Self::Hover, rest: &widget_core::Rest<ChartTarget>) -> Self::Hover {
        hovered_at(model, layout, rest.at, rest.over.as_ref())
    }

    fn settle(model: &TimeChartModel, layout: &ChartLayout, state: &ChartState) -> ChartState {
        settle(model, layout, state)
    }

    fn moved(model: &TimeChartModel) -> Option<&str> {
        model.spec().moved.as_deref()
    }

    fn stops(_: &TimeChartModel, layout: &ChartLayout) -> Vec<(ChartTarget, Rect)> {
        let Some((_, _, hits)) = layout.legend.as_ref().filter(|_| layout.readout.is_none()) else { return Vec::new() };
        hits.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_) | ChartTarget::LegendMore | ChartTarget::Unread)).cloned().collect()
    }

    fn tooltip(model: &TimeChartModel, layout: &ChartLayout, target: &ChartTarget, posed: Option<Rect>) -> Option<Tooltip> {
        if layout.months.is_some() || layout.panels.is_some() {
            return tooltip(model, layout, target);
        }
        if let (ChartTarget::Hour(h), Some(column)) = (target, posed) {
            return hour_tooltip(model, layout, *h, column);
        }
        let tip = tooltip(model, layout, target)?;
        Some(match (target, posed) {
            (ChartTarget::Gap(_) | ChartTarget::MarkerGap(_) | ChartTarget::Marker(_) | ChartTarget::Legend(_) | ChartTarget::LegendMore | ChartTarget::LabelMore | ChartTarget::Unread | ChartTarget::Label(_), Some(anchor)) => Tooltip { anchor, ..tip },
            _ => tip,
        })
    }

    fn resting(model: &TimeChartModel, _: &ChartLayout, _: &ChartState) -> Option<ChartTarget> {
        Some(ChartTarget::Hour(model.hour()))
    }

    fn foot(model: &TimeChartModel, state: &ChartState, _: &Ctx<'_>) -> widget_core::frame::Foot {
        let tidy = tidied(model, state);
        layout::foot(model, tidy.as_ref().unwrap_or(state))
    }

    fn empty(_: &TimeChartModel, layout: &ChartLayout) -> bool {
        layout.readout.is_none() && layout.panels.is_none() && layout.months.is_none() && layout.lines.is_empty() && layout.gaps.is_empty()
    }

    fn root_of(_: Option<&Self::Model>, state: &ChartState) -> Vec<String> {
        state.drill.map(|year| vec![format!("{}{year}", months::YEAR), format!("{}{year}", widget_core::drill::LABEL)]).unwrap_or_default()
    }

    fn rooted(state: &ChartState, root: &[String]) -> ChartState {
        let year = root.iter().find_map(|t| t.strip_prefix(months::YEAR)).and_then(|y| y.parse::<i32>().ok());
        if state.root == year && (year.is_none() || state.drill == year) {
            return state.clone();
        }
        ChartState { root: year, drill: year.or(state.drill), ..state.clone() }
    }

    fn holding(state: &ChartState, drill: &[String]) -> Option<ChartState> {
        let year = drill.iter().find_map(|t| t.strip_prefix(months::YEAR)).and_then(|y| y.parse::<i32>().ok())?;
        Some(if state.root.is_none_or(|root| root == year) { ChartState { drill: Some(year), ..state.clone() } } else { state.clone() })
    }

    fn back(_: Option<&Self::Model>, state: &ChartState) -> Option<widget_core::Drill> {
        if state.root.is_some() {
            return None;
        }
        state.drill.map(|year| widget_core::Drill { title: None, suffix: format!(" {} {year}", months::IN), parent: None, path: vec![year.to_string()] })
    }

    fn leave(state: &ChartState) -> ChartState {
        leave(state)
    }

    fn drawn(model: &TimeChartModel, layout: &ChartLayout) -> Vec<widget_core::Drawn> {
        marks::drawn(model, layout)
    }
}

fn hovered_at(model: &TimeChartModel, l: &ChartLayout, at: Point2, over: Option<&Hit<ChartTarget>>) -> <TimeChart as Family>::Hover {
    let hour = under(model, l, at, over);
    (over.map(|h| h.target.clone()), hour, hour.map(|_| at.x), hour.map(|_| at.y))
}

fn holds(l: &ChartLayout, at: f32) -> bool {
    [l.window, l.window_next].iter().all(|&(a, z)| a <= at && at < z)
}

fn hour_tooltip(model: &TimeChartModel, l: &ChartLayout, hour: i32, column: Rect) -> Option<Tooltip> {
    let plot = l.plot;
    let width = plot.width();
    let ((s0, e0), (s1, e1)) = (l.window, l.window_next);
    let at = (hour - l.origin) as f32;
    let placed = column.x0 > plot.x0 && width > 0.0;
    let c = (column.x0 - plot.x0) / width;
    let (ds, de) = (s1 - s0, e1 - e0);
    let den = c * (de - ds) + ds;
    let f = if placed && den != 0.0 { ((at - s0 - c * (e0 - s0)) / den).clamp(0.0, 1.0) } else { 0.0 };
    let (a, z) = (s0 + f * ds, e0 + f * de);
    let to_px = |d: f32| plot.x0 + (d - a) / (z - a) * width;
    let shown = match l.pointer.filter(|_| placed && z > a) {
        Some(px) => (l.origin.saturating_add((a + (px - plot.x0) / width * (z - a)).round() as i32)).clamp(model.origin(), model.hour()),
        None => hour,
    };
    let x = if placed && z > a { to_px((shown - l.origin) as f32) } else { column.x0 };
    let tip = tooltip(model, l, &ChartTarget::Hour(shown))?;
    Some(Tooltip { anchor: Rect::new(x, tip.anchor.y0, x + 1.0, tip.anchor.y1), ..tip })
}

fn hours(model: &TimeChartModel, l: &ChartLayout) -> (i32, i32) {
    let o = model.origin();
    (o.saturating_add(l.window.0.floor() as i32), o.saturating_add(l.window.1.ceil() as i32).min(model.hour()))
}

fn zoom_to(model: &TimeChartModel, a: f64, span: f64, cx: &Ctx<'_>) -> Zoom {
    let (first, last) = (i64::from(model.first()), i64::from(model.hour()));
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
        Some(Zoom::Whole) => (model.first(), model.hour()),
        None => hours(model, l),
    }
}

fn gap_hours(model: &TimeChartModel, key: &RowKey) -> Option<(i32, i32)> {
    model.gap(key).map(|g| (g.first, g.last.unwrap_or(model.hour()).min(model.hour())))
}

fn in_plot(l: &ChartLayout, at: Point2) -> bool {
    l.readout.is_none() && l.plot.contains(at)
}

pub fn under(model: &TimeChartModel, l: &ChartLayout, at: Point2, hit: Option<&Hit<ChartTarget>>) -> Option<i32> {
    let last = l.covered.saturating_sub(1) as f32;
    if let Some(p) = &l.panels {
        let (_, offset) = p.at(at)?;
        return (offset.round() <= last).then(|| l.origin.saturating_add(offset.round() as i32).clamp(model.first(), model.hour()));
    }
    if !in_plot(l, at) {
        return None;
    }
    if l.months.is_none() && l.window.1 > last && at.x >= l.to_px(f32::midpoint(last, last + 1.0)) {
        return None;
    }
    let over = hit.map(|h| &h.target);
    let h = match hit {
        _ if l.months.is_some() => l.hour_at(at.x),
        Some(Hit { target: ChartTarget::Plot | ChartTarget::Gap(_), local, .. }) => {
            let at = (l.x_origin + local.x).round().clamp(0.0, (l.covered.saturating_sub(1)) as f32);
            l.origin.saturating_add(at as i32).max(model.first())
        }
        _ => l.hour_at(at.x),
    };
    Some(match over.and_then(|over| if let ChartTarget::Gap(k) = over { gap_hours(model, k) } else { None }) {
        Some((a, z)) => h.clamp(a, z.max(a)),
        None => h,
    })
}

fn drawn(l: &ChartLayout, t: &ChartTarget) -> bool {
    if l.readout.is_some() {
        return matches!(t, ChartTarget::Readout);
    }
    let legend = |t: &ChartTarget| l.legend.as_ref().is_some_and(|(_, _, hits)| hits.iter().any(|(x, _)| x == t));
    match t {
        ChartTarget::Plot => true,
        ChartTarget::Hour(_) | ChartTarget::Readout => false,
        ChartTarget::Legend(k) => legend(t) || l.panels.as_ref().is_some_and(|p| p.entries.iter().any(|e| e.id.as_deref() == Some(k.as_str()))),
        ChartTarget::LegendMore | ChartTarget::Unread => legend(t),
        ChartTarget::LabelMore => l.label_more.is_some(),
        ChartTarget::Label(k) => l.labels.iter().any(|e| &e.key == k),
        ChartTarget::Marker(k) => l.markers.iter().any(|m| &m.key == k),
        ChartTarget::MarkerGap(k) => l.marker_gaps.iter().any(|g| &g.key == k),
        ChartTarget::Gap(k) => l.gaps.iter().any(|g| &g.key == k),
    }
}

fn rebased(zoom: Zoom, first: i32, last: i32) -> Zoom {
    match zoom {
        Zoom::Whole => Zoom::Whole,
        Zoom::Window(a, z) if (first..=last).contains(&a) => Zoom::Window(a, z),
        Zoom::Window(a, z) => {
            let (first, last) = (i64::from(first), i64::from(last));
            let span = i64::from(z) - i64::from(a);
            if span > last - first {
                return Zoom::Whole;
            }
            let a = i64::from(a).clamp(first, last - span);
            let at = |h: i64| i32::try_from(h).unwrap_or(i32::MAX);
            Zoom::Window(at(a), at(a + span))
        }
    }
}

pub fn settle(model: &TimeChartModel, l: &ChartLayout, state: &ChartState) -> ChartState {
    let mut s = tidied(model, state).unwrap_or_else(|| state.clone());
    if l.readout.is_some() {
        s.drag = None;
        s.cursor = None;
        s.hover = None;
        s.pointer_x = None;
        s.pointer_y = None;
    }
    s.over = s.over.take().filter(|t| drawn(l, t));
    s.labels.clone_from(&l.label_order);
    s
}

fn tidied(model: &TimeChartModel, state: &ChartState) -> Option<ChartState> {
    let (first, last) = (model.first(), model.hour());
    let inside = |h: &i32| (first..=last).contains(h);
    let gone = |k: &Option<RowKey>| k.as_ref().is_some_and(|k| !model.has_line(k));
    let hover = state.hover.filter(inside);
    let pointer = (state.pointer_x.filter(|_| hover.is_some()), state.pointer_y.filter(|_| hover.is_some()));
    let cursor = state.cursor.filter(inside);
    let drag = state.drag.as_ref().and_then(|d| match rebased(Zoom::Window(d.window.0, d.window.1), first, last) {
        Zoom::Window(a, z) => Some(Drag { window: (a, z), pressed: d.pressed.filter(inside), ..d.clone() }),
        Zoom::Whole => None,
    });
    let zoom = state.zoom.map(|z| rebased(z, first, last));
    let drill = state.drill.filter(|year| model.spec().months.is_some_and(|m| m.yearly) && years_of(model).contains(year)).or(state.root);
    let same = hover == state.hover && pointer == (state.pointer_x, state.pointer_y) && cursor == state.cursor && drag == state.drag && zoom == state.zoom && !gone(&state.line) && !gone(&state.focus) && drill == state.drill;
    (!same).then(|| ChartState {
        hover,
        pointer_x: pointer.0,
        pointer_y: pointer.1,
        cursor,
        drag,
        zoom,
        line: state.line.clone().filter(|_| !gone(&state.line)),
        focus: state.focus.clone().filter(|_| !gone(&state.focus)),
        drill,
        ..state.clone()
    })
}

fn years_of(model: &TimeChartModel) -> std::ops::RangeInclusive<i32> {
    let (first, last) = (model.first(), model.hour());
    game_base::calendar::month_year(game_base::calendar::month_index(first)).0..=game_base::calendar::month_year(game_base::calendar::month_index(last)).0
}

fn change(model: &TimeChartModel, line: Option<&RowKey>, hour: i32, forward: bool) -> Option<i32> {
    let found = model.keys().filter(|k| line.is_none_or(|l| *k == l)).filter_map(|k| model.change_hour(k, hour, forward));
    if forward { found.min() } else { found.max() }
}

fn activate_hour(model: &TimeChartModel, l: &ChartLayout, s: &mut ChartState, hour: i32) -> Option<Intent> {
    if l.months.as_ref().is_some_and(MonthsPlace::drills) {
        s.drill = Some(game_base::calendar::month_year(game_base::calendar::month_index(hour)).0);
        s.cursor = None;
        s.hover = None;
        return None;
    }
    let opens = model.spec().point.as_ref()?;
    let day: Arc<str> = Arc::from(widget_core::date::format_day(hour));
    Some(Intent::Drill(widget_core::drill::Into { ids: vec![Arc::from(format!("{HOUR_STEP}{hour}"))], name: Arc::clone(&day), title: day, view: Some(opens.clone().at(hour)) }))
}

pub fn leave(state: &ChartState) -> ChartState {
    ChartState { drill: state.root, cursor: None, hover: None, ..state.clone() }
}

fn month_step(m: &MonthsPlace, from: i32, forward: bool) -> Option<i32> {
    let i = m.index_of(from)?;
    let j = if forward { i.checked_add(1)? } else { i.checked_sub(1)? };
    m.slots.get(j).map(|s| m.hour_of(s))
}

fn first_reading(model: &TimeChartModel, line: Option<&RowKey>) -> Option<i32> {
    let seen = |k: &RowKey| {
        let mut at = model.first();
        loop {
            if !matches!(model.answer(k, at), Some(Answer::Absent { .. }) | None) {
                return Some(at);
            }
            at = model.change_hour(k, at, true)?;
        }
    };
    model.keys().filter(|k| line.is_none_or(|l| *k == l)).filter_map(seen).min()
}

fn announce(model: &TimeChartModel, line: Option<&RowKey>, hour: i32) -> Option<Intent> {
    let key = line.cloned().or_else(|| model.keys().next().cloned())?;
    Some(Intent::Announce(said_at(model, &key, hour)?.spoken()))
}

pub fn reduce(model: &TimeChartModel, l: &ChartLayout, state: &ChartState, input: &Input<ChartTarget>, cx: &Ctx<'_>) -> (ChartState, Vec<Intent>) {
    let mut s = state.clone();
    let mut intents = Vec::new();
    let rules = ListRules::of(cx);
    match input {
        Input::Move { at, over } => {
            if let Some(d) = s.drag.clone() {
                let dx = at.x - d.x;
                if dx.abs() >= rules.click_slop || d.moved {
                    let hours_moved = if l.px_per_hour > 0.0 { f64::from(dx / l.px_per_hour) } else { 0.0 };
                    s.zoom = Some(zoom_to(model, f64::from(d.window.0) - hours_moved, f64::from(d.window.1 - d.window.0), cx));
                    s.drag = Some(Drag { moved: true, ..d });
                }
            }
            (s.over, s.hover, s.pointer_x, s.pointer_y) = hovered_at(model, l, *at, over.as_ref());
        }
        Input::Leave => {
            s.hover = None;
            s.pointer_y = None;
            s.pointer_x = None;
            s.over = None;
            s.drag = None;
        }
        Input::Press { at, over, button: Button::Primary } if in_plot(l, *at) => {
            let pressed = under(model, l, *at, over.as_ref()).filter(|_| matches!(over.as_ref().map(|h| &h.target), Some(ChartTarget::Plot | ChartTarget::Gap(_))));
            s.drag = Some(Drag { x: at.x, window: shown(model, l, s.zoom), moved: false, pressed });
        }
        Input::Press { .. } => {}
        Input::Release { .. } if s.drag.as_ref().is_some_and(|d| d.moved) => s.drag = None,
        Input::Release { over, button: Button::Primary, .. } => {
            let pressed = s.drag.take().and_then(|d| d.pressed);
            match over.as_ref().map(|h| &h.target) {
                Some(ChartTarget::LegendMore) => s.legend_open = !s.legend_open,
                Some(ChartTarget::Legend(k)) => {
                    let entries = l.legend.as_ref().map(|(_, e, _)| e.as_slice()).or_else(|| l.panels.as_ref().map(|p| p.entries.as_slice())).unwrap_or_default();
                    intents.extend(widget_core::legend_toggle::intent(&model.spec().hidden, &widget_core::legend_toggle::ids(entries), k.as_str()));
                }
                Some(ChartTarget::Label(k)) => {
                    s.focus = if s.focus.as_ref() == Some(k) { None } else { Some(k.clone()) };
                }
                Some(ChartTarget::Plot | ChartTarget::Gap(_)) => {
                    if let Some(hour) = pressed {
                        intents.extend(activate_hour(model, l, &mut s, hour));
                    }
                }
                Some(ChartTarget::Readout | ChartTarget::Hour(_) | ChartTarget::Marker(_) | ChartTarget::MarkerGap(_) | ChartTarget::Unread | ChartTarget::LabelMore) | None => {}
            }
        }
        Input::Release { .. } => {}
        Input::Wheel { at, delta, .. } => {
            if delta.y != 0.0 && in_plot(l, *at) {
                let (a, z) = shown(model, l, s.zoom);
                let ratio = f64::from(cx.styles.time_chart.wheel_zoom_ratio);
                let factor = if delta.y > 0.0 { ratio } else { ratio.recip() };
                let pivot = f64::from(l.hour_at(at.x));
                let (a, z) = (f64::from(a), f64::from(z));
                let total = (f64::from(model.hour()) - f64::from(model.first())).max(1.0);
                let min = f64::from(cx.styles.time_chart.min_zoom_count).clamp(1.0, total);
                let old = (z - a).max(1.0);
                let span = (old * factor).round().clamp(min, total);
                s.zoom = Some(zoom_to(model, pivot - (pivot - a) * span / old, span, cx));
            }
        }
        Input::Key { .. } if l.readout.is_some() => {}
        Input::Key { nav, mods, .. } => {
            let line = s.line.clone();
            let from = s.cursor.unwrap_or(l.hour);
            let first = model.first();
            match nav {
                Nav::Left | Nav::Right => {
                    let next = match &l.months {
                        Some(m) => month_step(m, from, *nav == Nav::Right),
                        None => change(model, line.as_ref(), from, *nav == Nav::Right),
                    };
                    if let Some(h) = next {
                        s.cursor = Some(h);
                    }
                }
                Nav::Home if l.months.is_some() => s.cursor = l.months.as_ref().and_then(|m| Some(m.hour_of(m.slots.first()?))),
                Nav::Home => s.cursor = first_reading(model, line.as_ref()).or(Some(first)),
                Nav::End => s.cursor = Some(l.hour),
                Nav::Up | Nav::Down => {
                    let keys: Vec<&RowKey> = model.keys().collect();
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
                Nav::Activate if !mods.ctrl && !mods.alt => {
                    if let Some(hour) = s.shown_hour() {
                        intents.extend(activate_hour(model, l, &mut s, hour));
                    }
                }
                Nav::Escape if s.drill.is_some() => s = leave(&s),
                Nav::Escape => {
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
                s.drag = None;
            }
        }
    }
    (s, intents)
}

pub const PART_UNRECORDED: &str = "Not recorded at some of these hours.";
pub const PART_ABSENT: &str = "Absent at some of these hours.";
pub const NONE_RECORDED: &str = "Not recorded at any of these hours.";
pub const NONE_HELD: &str = "Absent at all of these hours.";
pub const PART_PARTIAL: &str = "Some readings in these hours are partial.";
pub const PLOTTED: &str = "The chart holds only the plotted position of these hours, not their recorded values.";
pub const PARTLY_ABSENT: &str = "Absent where recorded; not recorded at some of these hours.";
pub const PARTLY_MISSING: &str = "Listed without a recorded value at some of these hours; not recorded at some of these hours.";
pub const COMPOSED_DARK: &str = "The recording is dark for part of these hours.";
pub const COMPOSED_PARTIAL: &str = "A contributor's reading in these hours is partial.";
pub const COMPOSED_MISSING: &str = "A contributor has no recorded value at some of these hours.";
pub const COMPOSED_NEGATIVE: &str = "A contributor is negative, so no share can be drawn.";
pub const COMPOSED_ZERO: &str = "The total is zero, so no share can be drawn.";
pub const LEFT_WITHIN: &str = "It left the listing at some hour in";
pub const NONE_MIXED: &str = "Listed without a recorded value at some of these hours and absent at the others.";

fn composed(c: Composition) -> Option<&'static str> {
    match c {
        Composition::Exact => None,
        Composition::Dark => Some(COMPOSED_DARK),
        Composition::Partial => Some(COMPOSED_PARTIAL),
        Composition::Missing => Some(COMPOSED_MISSING),
        Composition::Negative => Some(COMPOSED_NEGATIVE),
        Composition::ZeroTotal => Some(COMPOSED_ZERO),
    }
}

pub const TOTAL: &str = "Total";
pub const RANGES: &str = "A range is the lowest and highest reading in the hours this column covers.";

fn shares(model: &TimeChartModel, said: &[(&RowKey, Said<'_>)], hour: i32) -> Option<(Vec<Option<String>>, Fixed)> {
    let counts: Vec<Fixed> = said.iter().map(|(key, _)| layer_value(model, key, hour).filter(|m| !m.is_negative())).collect::<Option<_>>()?;
    let total = counts.iter().try_fold(Fixed::ZERO, |sum, &c| sum.checked_add(c).ok())?;
    let parts = counts
        .iter()
        .map(|&c| Ratio::of(c, total).ok().flatten().and_then(|r| format_share_ratio(r.numerator(), r.denominator()).ok()))
        .collect();
    Some((parts, total))
}

fn layer_value(model: &TimeChartModel, key: &RowKey, hour: i32) -> Option<Fixed> {
    match model.answer(key, hour) {
        Some(Answer::At { value, .. }) => value.exact(),
        Some(Answer::Held { exact: Some((lo, hi)), .. }) if lo == hi => Some(lo),
        Some(Answer::Absent { .. }) => Some(Fixed::ZERO),
        _ => None,
    }
}

fn stack_sum(model: &TimeChartModel, said: &[(&RowKey, Said<'_>)], hour: i32) -> Value {
    let layers = said.iter().filter(|(key, _)| model.role(key) != Role::Ceiling);
    let mut total = Some(Fixed::ZERO);
    for (key, _) in layers {
        total = total.zip(layer_value(model, key, hour)).and_then(|(sum, v)| sum.checked_add(v).ok());
    }
    total.map_or_else(|| Value::NotRecorded(widget_core::value::Reason::new(crate::facts::STACK_UNREAD).expect("fixed reason")), Value::known)
}

fn read_sum(model: &TimeChartModel, read: &TimeChartModel, said: &[(&RowKey, Said<'_>)], hour: i32) -> Value {
    let mut total = Some(Fixed::ZERO);
    for (key, _) in said.iter().filter(|(key, _)| model.role(key) != Role::Ceiling) {
        let layer = if read.has_line(key) { layer_value(read, key, hour) } else { Some(Fixed::ZERO) };
        total = total.zip(layer).and_then(|(sum, v)| sum.checked_add(v).ok());
    }
    total.map_or_else(|| Value::NotRecorded(widget_core::value::Reason::new(crate::facts::STACK_UNREAD).expect("fixed reason")), Value::known)
}

fn with_share(row: TipRow, share: &str) -> TipRow {
    let value = match row.value {
        TipValue::Figure(figure) => TipValue::Figure(format!("{share} \u{b7} {figure}")),
        other => other,
    };
    TipRow { value, ..row }
}

fn fact_rows(model: &TimeChartModel, line: &str, hour: i32, indent: bool) -> impl Iterator<Item = TipRow> {
    model.fact_at(line, hour).into_iter().map(move |(spec, value)| TipRow { indent, ..TipRow::of(&*spec.label, &widget_core::fact::printed(&value, &spec.format)) })
}

pub const MONTH_TOTAL_UNREAD: &str = "A bar's reading in this month is not recorded.";
pub const PART_UNREAD: &str = "A part of this layer is not recorded at this hour.";

fn part_rows(model: &TimeChartModel, paints: &crate::paints::Paints, key: &RowKey, hour: i32, (count, other): (usize, scene_style::ColourRole)) -> Vec<TipRow> {
    let parts: Vec<&RowKey> = model.parts_of(key).filter(|part| !matches!(model.answer(part, hour), None | Some(Answer::Absent { .. }))).collect();
    let mut named: Vec<(String, Paint, Vec<&RowKey>)> = Vec::new();
    for part in &parts {
        let name = crate::facts::name_of(model.name(part)).drawn;
        match named.iter_mut().find(|(n, ..)| *n == name) {
            Some((.., keys)) => keys.push(part),
            None => named.push((name, model.paint(part), vec![part])),
        }
    }
    let layers: Vec<(String, Paint, Vec<&RowKey>)> = paints.layers(named, count, Paint::Role(other)).into_iter().map(|(name, paint, keys)| (name, paint, keys.into_iter().flatten().collect())).collect();
    layers
        .into_iter()
        .filter_map(|(name, paint, keys)| {
            let said: Vec<Said<'_>> = keys.iter().map(|k| said_at(model, k, hour)).collect::<Option<_>>()?;
            let at = said.first().map(|s| s.at);
            let sum = said.iter().try_fold(Fixed::ZERO, |a, s| s.measured.and_then(|b| a.checked_add(b).ok()));
            let row = match (sum, said.as_slice()) {
                (Some(v), _) if v == Fixed::ZERO => return None,
                (Some(v), _) => TipRow::of(name, &formatted(&Value::known(v), model)),
                (None, [one]) if one.range => TipRow::of(name, &one.text),
                (None, _) if said.iter().any(|s| s.range) => TipRow::new(name, TipValue::Pending),
                (None, _) => TipRow::of(name, &formatted(&Value::NotRecorded(widget_core::value::Reason::new(PART_UNREAD).expect("fixed reason")), model)),
            };
            Some(TipRow { indent: true, hour: at, ..row.swatch(paint) })
        })
        .collect()
}

pub const YEAR_PART_UNREAD: &str = "Not recorded in some months of this year.";
pub const MARKERS: &str = "Events";

fn month_row(model: &TimeChartModel, label: impl Into<String>, value: &Value, short: Option<&'static str>) -> TipRow {
    let bounded = short.zip(value.exact()).map(|(why, figure)| Value::partial(figure, widget_core::Reason::from(why), widget_core::Bound::AtLeast));
    TipRow::of(label, &formatted(bounded.as_ref().unwrap_or(value), model))
}

pub const MONTH_PART_UNREAD: &str = "Nothing recorded for this month.";

fn unread(why: &'static str) -> Value {
    Value::NotRecorded(widget_core::value::Reason::new(why).expect("fixed reason"))
}

fn year_rows(model: &TimeChartModel, l: &ChartLayout, col: &months::MonthCol) -> Vec<TipRow> {
    model
        .keys()
        .filter(|key| col.missing.contains(key) || crate::layout::drawn_in(model, key, l.window))
        .filter_map(|key| {
            let value = match col.parts.iter().find(|p| &p.key == key) {
                Some(p) if p.value.is_zero() && col.whole() && col.missing.is_empty() => return None,
                Some(p) => p.value.clone(),
                None if col.missing.contains(key) => unread(YEAR_PART_UNREAD),
                None => return None,
            };
            let name = crate::facts::name_of(model.name(key)).drawn;
            let short = col.unread.contains(key).then_some(YEAR_PART_UNREAD);
            Some(month_row(model, name, &value, short).swatch(l.paints.line(model, key)).art(model.art(key).filter(|a| a.is_flag()).cloned()))
        })
        .collect()
}

fn month_tooltip(model: &TimeChartModel, l: &ChartLayout, m: &MonthsPlace, hour: i32) -> Option<Tooltip> {
    let s = m.slot_of(hour)?;
    let (first, last) = (&m.cols[s.cols.0], &m.cols[s.cols.1]);
    let at = last.hour;
    let title = if s.folded() { months::span_title(first, last, m.columns) } else { months::title(last, m.columns) };
    let mut rows = Vec::new();
    let annual = m.columns == months::Columns::Years && !s.folded();
    let cols = &m.cols[s.cols.0..=s.cols.1];
    if cols.iter().all(|c| c.outside) {
        let rows = model.keys().map(|key| TipRow::new(crate::facts::name_of(model.name(key)).drawn, TipValue::NotApplicable).swatch(l.paints.line(model, key)).art(model.art(key).filter(|a| a.is_flag()).cloned())).collect();
        return Some(Tooltip::new(title, None, rows, Rect::new(s.x0, l.plot.y0, s.x1, l.plot.y1)));
    }
    if annual {
        rows = year_rows(model, l, last);
    } else {
        for key in model.keys() {
            if model.answer(key, at).is_some_and(|answer| months::earlier(&answer, last.last)) {
                let name = crate::facts::name_of(model.name(key)).drawn;
                rows.push(TipRow::of(name, &formatted(&unread(MONTH_PART_UNREAD), model)).swatch(l.paints.line(model, key)).art(model.art(key).filter(|a| a.is_flag()).cloned()));
                continue;
            }
            let Some(said) = said_at(model, key, at) else { continue };
            if said.measured == Some(Fixed::ZERO) && !crate::layout::drawn_in(model, key, l.window) {
                continue;
            }
            rows.push(said.row().swatch(l.paints.line(model, key)).art(model.art(key).filter(|a| a.is_flag()).cloned()));
            rows.extend(fact_rows(model, key.as_str(), at, true));
        }
        rows.extend(fact_rows(model, "", at, false));
    }
    if model.keys().len() > 1 {
        let value = last.total().filter(|_| annual || last.whole()).unwrap_or_else(|| unread(MONTH_TOTAL_UNREAD));
        let short = (annual && !last.whole()).then_some(YEAR_PART_UNREAD);
        rows.insert(0, month_row(model, TOTAL, &value, short).unit(model.spec().unit.as_deref()).strong());
    }
    for row in &mut rows {
        row.hour = None;
    }
    let drawn: Vec<&str> = s.labels.iter().map(|label| label.text.as_str()).collect();
    let title_seen = drawn.contains(&title.as_str()) || drawn.join(" ") == title;
    Some(Tooltip { title_seen, ..Tooltip::new(title, None, rows, Rect::new(s.x0, l.plot.y0, s.x1, l.plot.y1)) })
}

fn hovered_tooltip(model: &TimeChartModel, l: &ChartLayout, h: i32, exact: Option<&Exactly>) -> Option<Tooltip> {
    let nearest = l.hover.as_ref().and_then(|x| x.nearest.as_ref());
    let parted = model.spec().form == Form::Lines && model.has_parts();
    let mut said: Vec<(&RowKey, Said<'_>)> = model.keys().filter(|key| model.role(key) != Role::Part).filter(|key| l.panels.is_none() || Some(*key) == nearest).filter_map(|key| Some((key, said_hovered(model, exact, key, h)?))).collect();
    let exact_read = exact.and_then(|e| e.read.as_ref().ok());
    let unheld = |key: &RowKey| exact_read.is_some_and(|r| !r.has_line(key));
    let stacked = model.spec().form != Form::Lines;
    let summed = stacked.then(|| match (model.spec().form == Form::Share, exact_read) {
        (true, _) => None,
        (false, Some(exact_read)) => Some(read_sum(model, exact_read, &said, h)),
        (false, None) => Some(stack_sum(model, &said, h)),
    });
    let crowded = stacked && said.len() > l.tip_rows;
    if crowded {
        said.retain(|(key, s)| !unheld(key) && s.measured != Some(Fixed::ZERO));
    }
    let ranged = said.iter().any(|(_, s)| s.range);
    if crowded || !stacked {
        said.sort_by(|a, b| b.1.measured.cmp(&a.1.measured));
    } else {
        said.reverse();
    }
    let wide: Vec<TipRow> = if stacked { fact_rows(exact_read.map_or(model, |read| &**read), "", h, false).collect() } else { Vec::new() };
    let head = usize::from(stacked) + wide.len();
    let room = l.tip_rows.saturating_sub(head);
    let cut = said.len() + head > l.tip_rows;
    let kept = room.saturating_sub(1).max(1);
    if let Some(at) = model.spec().followed.as_ref().and_then(|f| said.iter().position(|(k, _)| *k == f)).filter(|&at| cut && room > 0 && at >= kept) {
        let followed = said.remove(at);
        said.insert(kept - 1, followed);
    }
    let shares = (model.spec().form == Form::Share).then(|| shares(model, &said, h)).flatten();
    let lines: Vec<TipRow> = said
        .iter()
        .enumerate()
        .map(|(i, (key, s))| {
            let row = match shares.as_ref().and_then(|(parts, _)| parts[i].as_deref()) {
                _ if unheld(key) => TipRow::new(s.name.drawn.clone(), TipValue::NotApplicable),
                Some(share) => with_share(s.row(), share),
                None => s.row(),
            };
            let row = if s.span.is_some() { TipRow { hour: None, ..row } } else { row };
            row.swatch(l.paints.line(model, key)).art(model.art(key).filter(|a| a.is_flag()).cloned())
        })
        .collect();
    let px = l.hover.as_ref().map_or(l.plot.x1, |x| x.px);
    if let Some(why) = (model.spec().form != Form::Lines).then(|| model.held_column(h)).flatten().and_then(composed) {
        widget_core::missing::met(why, None, Some(h));
    }
    let read = lines.first().and_then(|r| r.hour).filter(|&at| lines.iter().all(|r| r.hour == Some(at)));
    let mut rows = Vec::with_capacity(lines.len() + 1);
    if stacked {
        let total = match (&shares, summed.flatten()) {
            (Some((_, total)), _) => Value::known(*total),
            (None, Some(total)) => total,
            (None, None) => stack_sum(model, &said, h),
        };
        rows.push(TipRow::of(TOTAL, &formatted(&total, model)).unit(model.spec().unit.as_deref()).strong());
        rows.extend(wide);
    }
    for ((key, _), row) in said.iter().zip(lines) {
        let row = row.about(series_fact(key));
        let focused = parted && Some(*key) == nearest;
        rows.push(if focused { row.strong() } else { row });
        if focused {
            let parts = match exact.map(|e| &e.read) {
                Some(Ok(read)) if read.has_line(key) => part_rows(read, &l.paints, key, h, l.parts),
                _ => part_rows(model, &l.paints, key, h, l.parts),
            };
            rows.extend(parts);
        }
        rows.extend(fact_rows(exact_read.filter(|read| read.has_line(key)).map_or(model, |read| &**read), key.as_str(), h, true));
    }
    if !stacked {
        rows.extend(fact_rows(exact_read.map_or(model, |read| &**read), "", h, false));
    }
    let at = read.unwrap_or(h);
    let tip = Tooltip::new(model.spec().measure.to_string(), Some(at), rows, Rect::new(px, l.plot.y0, px + 1.0, l.plot.y1));
    let _ = ranged;
    let mut labelled = widget_core::tooltip::Seen::new();
    for e in l.labels.iter().filter(|_| h == model.hour()).filter(|e| !e.value.truncated) {
        figure_seen(e, &mut labelled);
    }
    Some(Tooltip { title_seen: true, ..tip }.beyond(&labelled))
}

fn said_row(model: &TimeChartModel, l: &ChartLayout, k: &RowKey) -> Option<TipRow> {
    let said = said_last(model, k)?;
    Some(TipRow::of(said.name.drawn, &said.text).swatch(l.paints.line(model, k)).art(model.art(k).filter(|a| a.is_flag()).cloned()).at(said.at).about(series_fact(k)))
}

const FACT_SERIES: &str = "series";

fn series_fact(key: &RowKey) -> widget_core::tooltip::Of {
    widget_core::tooltip::Of::field(FACT_SERIES).part(key.as_str())
}

fn figure_seen(e: &crate::layout::EndLabel, seen: &mut widget_core::tooltip::Seen) {
    for key in std::iter::once(&e.key).chain(&e.with) {
        seen.shows(series_fact(key), e.drawn.clone());
    }
}

fn label_seen(e: &crate::layout::EndLabel) -> widget_core::tooltip::Seen {
    let mut seen = widget_core::tooltip::Seen::new();
    if e.name.as_ref().is_some_and(|name| !name.truncated && !name.glyphs.is_empty()) {
        seen.shows(widget_core::tooltip::Of::name(), e.full_name.clone());
    }
    if !e.value.truncated {
        figure_seen(e, &mut seen);
    }
    seen
}

pub fn tooltip(model: &TimeChartModel, l: &ChartLayout, target: &ChartTarget) -> Option<Tooltip> {
    match target {
        ChartTarget::Hour(h) if l.months.is_some() => month_tooltip(model, l, l.months.as_ref()?, *h),
        ChartTarget::Hour(h) => {
            let hover = l.hover.as_ref();
            match hover.and_then(|x| x.held.as_ref()).filter(|_| Exactly::at(hover.and_then(|x| x.exact.as_ref()), *h).is_none()) {
                Some(held) => hovered_tooltip(model, l, held.hour, Some(held)),
                None => hovered_tooltip(model, l, *h, Exactly::at(hover.and_then(|x| x.exact.as_ref()), *h)),
            }
        }
        ChartTarget::Label(k) if l.labels.iter().any(|e| &e.key == k && !e.with.is_empty()) => {
            let e = l.labels.iter().find(|e| &e.key == k)?;
            let rows: Vec<TipRow> = std::iter::once(k).chain(&e.with).filter_map(|k| said_row(model, l, k)).collect();
            Some(Tooltip::new(e.full_name.clone(), None, rows, l.plot).beyond(&label_seen(e)))
        }
        ChartTarget::Legend(k) | ChartTarget::Label(k) => {
            let said = said_last(model, k)?;
            let rows = vec![TipRow::of(said.label, &said.text).swatch(l.paints.line(model, k)).at(said.at).about(series_fact(k))];
            let key = l.legend.as_ref().filter(|_| matches!(target, ChartTarget::Legend(_))).and_then(|(_, entries, hits)| hits.iter().find(|(t, _)| t == target).and_then(|(_, rect)| widget_core::paint::legend_tip(entries, k.0.as_ref(), *rect)));
            let tip = Tooltip::new(said.name.drawn, Some(said.at), rows, key.as_ref().map_or(l.plot, |k| k.anchor)).art(model.art(k).filter(|a| a.is_flag()).cloned());
            let tip = match l.labels.iter().find(|e| &e.key == k).filter(|_| matches!(target, ChartTarget::Label(_))) {
                Some(e) => tip.beyond(&label_seen(e)),
                None => tip,
            };
            Some(Tooltip { click: key.and_then(|k| k.click), ..tip })
        }
        ChartTarget::LegendMore => l.legend.as_ref().and_then(|(rect, entries, _)| widget_core::paint::more_tip(entries, *rect)),
        ChartTarget::LabelMore => {
            let more = l.label_more.as_ref()?;
            let rows: Vec<TipRow> = more.keys.iter().filter_map(|k| said_row(model, l, k)).collect();
            Some(Tooltip::new(widget_core::paint::more_label(more.keys.len()), None, rows, more.rect))
        }
        ChartTarget::Readout => l.readout.as_ref().filter(|r| r.said.truncated || r.said.width <= 0.0).map(|r| Tooltip::new(r.spoken.clone(), None, Vec::new(), r.rect)),
        ChartTarget::Unread => {
            let m = l.months.as_ref()?;
            let anchor = l.legend.as_ref().and_then(|(_, _, hits)| hits.iter().find(|(t, _)| t == target).map(|(_, r)| *r)).unwrap_or(l.plot);
            let rows = m
                .slots
                .iter()
                .filter(|s| m.unread(s) || m.short(s))
                .map(|s| {
                    let parts = &m.cols[s.cols.0].parts;
                    let sum = m.short(s).then(|| Value::sum(parts.iter().map(|p| &p.value)).ok()).flatten();
                    let value = sum.unwrap_or_else(|| unread(MONTH_PART_UNREAD));
                    month_row(model, m.slot_title(s), &value, Some(months::PART_UNREAD))
                })
                .collect();
            Some(Tooltip::new(months::UNREAD_KEY.to_owned(), None, rows, anchor))
        }
        ChartTarget::Plot => None,
        ChartTarget::Gap(k) => {
            let g = model.gap(k)?;
            let last = g.last.unwrap_or(model.hour()).min(model.hour());
            widget_core::missing::met(&g.reason, None, Some(g.first));
            let anchor = l.gaps.iter().find(|p| &p.key == k).map_or(l.plot, |p| Rect::new(l.to_px(p.x0), l.plot.y0, l.to_px(p.x1), l.plot.y1));
            let title = format!("{} \u{b7} {}", g.kind.label(), widget_core::date::format_date_range(g.first, last));
            Some(Tooltip::new(title, Some(g.first), Vec::new(), anchor))
        }
        ChartTarget::MarkerGap(k) => {
            let g = model.marker_gap(k)?;
            let last = g.last.unwrap_or(model.hour()).min(model.hour());
            widget_core::missing::met(&g.reason, None, Some(g.first));
            let anchor = l.marker_gaps.iter().find(|p| &p.key == k).map_or(l.marker_lane, |p| Rect::new(l.to_px(p.x0), l.marker_lane.y0, l.to_px(p.x1), l.marker_lane.y1));
            let title = format!("{} \u{b7} {}", widget_core::body::STATE_NOT_RECORDED, widget_core::date::format_date_range(g.first, last));
            Some(Tooltip::new(title, Some(g.first), Vec::new(), anchor))
        }
        ChartTarget::Marker(k) => {
            let t = &model.markers;
            let i = t.position(k)?;
            let cell_text = |c: &str| t.column(c).and_then(|c| t.get(i, c)).and_then(|cell| cell.text());
            let hour = t.column(col::HOUR).and_then(|c| t.get(i, c)).and_then(|cell| cell.int()).and_then(|h| i32::try_from(h).ok());
            let placed = l.markers.iter().find(|m| &m.key == k);
            let anchor = placed.map_or(l.marker_lane, |m| m.hit);
            let shown = |c: &str| {
                cell_text(c).map(|value| match value {
                    TextValue::Known(text) | TextValue::Partial { text, .. } => text.as_str().to_owned(),
                    TextValue::NotApplicable(_) => widget_core::missing::BLANK_VALUE.to_owned(),
                    TextValue::NotRecorded(reason) | TextValue::Pending(reason) => {
                        widget_core::missing::met_reason(reason, hour);
                        widget_core::missing::BLANK_VALUE.to_owned()
                    }
                })
            };
            let folded = placed.map_or(&[][..], |m| m.folded.as_slice());
            if folded.is_empty() {
                return Some(Tooltip::new(shown(col::TITLE).unwrap_or_default(), hour, Vec::new(), anchor).sub(shown(col::DETAIL)));
            }
            let row_of = |key: &RowKey| {
                let i = t.position(key)?;
                let title = crate::facts::name_of(t.column(col::TITLE).and_then(|c| t.get(i, c)).and_then(|cell| cell.text())).drawn;
                let at = t.column(col::HOUR).and_then(|c| t.get(i, c)).and_then(|cell| cell.int()).and_then(|h| i32::try_from(h).ok())?;
                Some(TipRow::new(title, TipValue::Text(widget_core::date::format_day(at))).at(at))
            };
            let rows: Vec<TipRow> = std::iter::once(k).chain(folded).filter_map(row_of).collect();
            Some(Tooltip::new(format!("{} {}", rows.len(), MARKERS), hour, rows, anchor))
        }
    }
}
