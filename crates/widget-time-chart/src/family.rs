use std::sync::Arc;

use scene_marks::{Point as Point2, Rect};
use widget_core::list::ListRules;
use widget_core::model::RowKey;
use widget_core::fixed::Ratio;
use widget_core::format::format_share_ratio;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Button, Ctx, Family, Fixed, Hit, Input, Intent, Nav, Out, Previous, TextValue, Value};

use crate::facts::{Said, formatted, last_before_ending, said_at, said_hovered, said_last};
use crate::layout::{self, ChartLayout, ChartState, ChartTarget, Drag, Exactly, Zoom};
use crate::marks;
use crate::model::{Answer, Composition, Form, Role, TimeChartModel, col};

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

    const FADES_IN_PLAY: bool = false;

    fn expanded(state: &mut ChartState, on: bool) -> bool {
        std::mem::replace(&mut state.expanded, on) != on
    }

    fn played(state: &mut ChartState, hour: Option<i32>) -> bool {
        let changed = state.playback != hour;
        state.playback = hour;
        changed
    }

    fn layout(model: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, body: Rect, cx: &Ctx<'_>, previous: Option<Previous<'_, TimeChart>>) -> ChartLayout {
        let tidy = tidied(model, state);
        layout::layout(model, next, tidy.as_ref().unwrap_or(state), body, cx, previous)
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

    fn rest(model: &TimeChartModel, layout: &ChartLayout, state: &mut ChartState, rest: &widget_core::Rest<ChartTarget>) -> bool {
        let hover = hovered_at(model, layout, rest.at, rest.over.as_ref());
        let changed = hover != (state.over.clone(), state.hover, state.pointer_x, state.pointer_y);
        if changed {
            (state.over, state.hover, state.pointer_x, state.pointer_y) = hover;
        }
        changed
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


    fn foot(model: &TimeChartModel, state: &ChartState, _: &Ctx<'_>) -> widget_core::frame::Foot {
        let tidy = tidied(model, state);
        layout::foot(model, tidy.as_ref().unwrap_or(state))
    }

    fn empty(_: &TimeChartModel, layout: &ChartLayout) -> bool {
        layout.readout.is_none() && marks::says_nothing(layout)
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

fn hovered_at(model: &TimeChartModel, l: &ChartLayout, at: Point2, over: Option<&Hit<ChartTarget>>) -> (Option<ChartTarget>, Option<i32>, Option<f32>, Option<f32>) {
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
        ChartTarget::Label(k) => l.labels.iter().any(|e| &e.key == k || e.with.contains(k)),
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
    let gone = |k: &Option<RowKey>| k.as_ref().is_some_and(|k| model.hidden(k) || !model.has_line(k));
    let hover = state.hover.filter(inside);
    let pointer = (state.pointer_x.filter(|_| hover.is_some()), state.pointer_y.filter(|_| hover.is_some()));
    let cursor = state.cursor.filter(inside);
    let drag = state.drag.as_ref().and_then(|d| match rebased(Zoom::Window(d.window.0, d.window.1), first, last) {
        Zoom::Window(a, z) => Some(Drag { window: (a, z), pressed: d.pressed.filter(inside), ..d.clone() }),
        Zoom::Whole => None,
    });
    let zoom = state.zoom.map(|z| rebased(z, first, last));
    let drill = state.drill.filter(|year| model.spec().months.is_some_and(|m| m.yearly) && years_of(model).contains(year)).or(state.root);
    let same = hover == state.hover && pointer == (state.pointer_x, state.pointer_y) && cursor == state.cursor && drag == state.drag && zoom == state.zoom && !gone(&state.line) && drill == state.drill;
    (!same).then(|| ChartState {
        hover,
        pointer_x: pointer.0,
        pointer_y: pointer.1,
        cursor,
        drag,
        zoom,
        line: state.line.clone().filter(|_| !gone(&state.line)),
        drill,
        ..state.clone()
    })
}

fn years_of(model: &TimeChartModel) -> std::ops::RangeInclusive<i32> {
    let (first, last) = (model.first(), model.hour());
    game_values::calendar::month_year(game_values::calendar::month_index(first)).0..=game_values::calendar::month_year(game_values::calendar::month_index(last)).0
}

fn change(model: &TimeChartModel, line: Option<&RowKey>, hour: i32, forward: bool) -> Option<i32> {
    let found = model.visible_keys().filter(|k| line.is_none_or(|l| *k == l)).filter_map(|k| model.change_hour(k, hour, forward));
    if forward { found.min() } else { found.max() }
}

fn activate_hour(model: &TimeChartModel, l: &ChartLayout, s: &mut ChartState, hour: i32) -> Option<Intent> {
    if l.months.as_ref().is_some_and(MonthsPlace::drills) {
        s.drill = Some(game_values::calendar::month_year(game_values::calendar::month_index(hour)).0);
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
    model.visible_keys().filter(|k| line.is_none_or(|l| *k == l)).filter_map(seen).min()
}

fn announce(model: &TimeChartModel, layout: &ChartLayout, line: Option<&RowKey>, hour: i32) -> Option<Intent> {
    let key = line.or_else(|| model.visible_keys().next())?;
    let Some(years) = layout.months.as_ref().filter(|m| m.drills()) else {
        return Some(Intent::Announce(said_at(model, key, hour)?.spoken()));
    };
    let slot = years.slot_of(hour)?;
    let col = &years.cols[slot.cols.0];
    let (name, value) = match line {
        Some(key) => (crate::facts::name_of(model.name(key)).spoken, col.parts.iter().find(|p| &p.key == key).map(|p| p.value.clone())),
        None => (TOTAL.to_owned(), col.total()),
    };
    let spoken = match value {
        Some(value) => formatted(&value, model).spoken,
        None if col.outside => NONE_HELD.to_owned(),
        None => months::UNREAD_KEY.to_owned(),
    };
    Some(Intent::Announce(format!("{name}, {}: {spoken}", years.slot_title(slot))))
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
                Some(ChartTarget::Legend(k) | ChartTarget::Label(k)) => intents.push(widget_core::legend_toggle::intent(&model.spec().hidden, k.as_str())),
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
                Nav::End if l.months.is_some() => s.cursor = l.months.as_ref().and_then(|m| Some(m.hour_of(m.slots.last()?))),
                Nav::End => s.cursor = Some(l.hour),
                Nav::Up | Nav::Down => {
                    let keys: Vec<&RowKey> = model.visible_keys().collect();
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
                    s.zoom = None;
                }
                _ => {}
            }
            let moved = s.cursor != state.cursor || s.line != state.line;
            if moved
                && let Some(h) = s.cursor
                && let Some(a) = announce(model, l, s.line.as_ref(), h)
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

pub(crate) const PART_UNRECORDED: &str = "Not recorded at some of these hours.";
pub(crate) const PART_ABSENT: &str = "Absent at some of these hours.";
pub(crate) const NONE_RECORDED: &str = "Not recorded at any of these hours.";
pub(crate) const NONE_HELD: &str = "Absent at all of these hours.";
pub(crate) const PART_PARTIAL: &str = "Some readings in these hours are partial.";
pub(crate) const PLOTTED: &str = "The chart holds only the plotted position of these hours, not their recorded values.";
pub(crate) const PARTLY_ABSENT: &str = "Absent where recorded; not recorded at some of these hours.";
pub(crate) const PARTLY_MISSING: &str = "Listed without a recorded value at some of these hours; not recorded at some of these hours.";
pub(crate) const COMPOSED_DARK: &str = "The recording is dark for part of these hours.";
pub(crate) const COMPOSED_PARTIAL: &str = "A contributor's reading in these hours is partial.";
pub(crate) const COMPOSED_MISSING: &str = "A contributor has no recorded value at some of these hours.";
pub(crate) const COMPOSED_NEGATIVE: &str = "A contributor is negative, so no share can be drawn.";
pub(crate) const COMPOSED_ZERO: &str = "The total is zero, so no share can be drawn.";
pub(crate) const LEFT_WITHIN: &str = "It left the listing at some hour in";
pub(crate) const NONE_MIXED: &str = "Listed without a recorded value at some of these hours and absent at the others.";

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

pub(crate) const MONTH_TOTAL_UNREAD: &str = "A bar's reading in this month is not recorded.";
pub(crate) const YEAR_PART_UNREAD: &str = "Not recorded in some months of this year.";
pub const MARKERS: &str = "Events";

pub(crate) const MONTH_PART_UNREAD: &str = "Nothing recorded for this month.";

fn unread(why: &'static str) -> Value {
    Value::NotRecorded(widget_core::value::Reason::new(why).expect("fixed reason"))
}

fn year_rows(model: &TimeChartModel, l: &ChartLayout, col: &months::MonthCol) -> Vec<TipRow> {
    model
        .visible_keys()
        .filter_map(|key| {
            let incomplete = col.missing.contains(key) || col.unread.contains(key);
            if !incomplete && !crate::layout::drawn_in(model, key, l.window) {
                return None;
            }
            let value = match col.parts.iter().find(|p| &p.key == key) {
                Some(p) if p.value.is_nothing() => return None,
                Some(p) => p.value.clone(),
                None if incomplete => unread(YEAR_PART_UNREAD),
                None => return None,
            };
            let name = crate::facts::name_of(model.name(key)).drawn;
            Some(series_row(TipRow::of(name, &formatted(&value, model)), model, l, key))
        })
        .collect()
}

fn series_row(row: TipRow, model: &TimeChartModel, l: &ChartLayout, key: &RowKey) -> TipRow {
    let row = row.swatch(l.paints.line(model, key));
    match model.art(key) {
        Some(art) if art.is_flag() => row.art(Some(art.clone())),
        icon => row.label_icon(icon),
    }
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
        let rows = model.visible_keys().map(|key| series_row(TipRow::new(crate::facts::name_of(model.name(key)).drawn, TipValue::NotApplicable), model, l, key)).collect();
        return Some(Tooltip::new(title, None, rows, Rect::new(s.x0, l.plot.y0, s.x1, l.plot.y1)));
    }
    if annual {
        rows = year_rows(model, l, last);
    } else {
        for key in model.visible_keys() {
            if model.answer(key, at).is_some_and(|answer| months::earlier(&answer, last.last)) {
                let name = crate::facts::name_of(model.name(key)).drawn;
                rows.push(series_row(TipRow::of(name, &formatted(&unread(MONTH_PART_UNREAD), model)), model, l, key));
                continue;
            }
            let Some(said) = said_at(model, key, at) else { continue };
            if said.measured == Some(Fixed::ZERO) && !crate::layout::drawn_in(model, key, l.window) {
                continue;
            }
            rows.push(series_row(said.row(), model, l, key));
            rows.extend(fact_rows(model, key.as_str(), at, true));
        }
        rows.extend(fact_rows(model, "", at, false));
    }
    if model.visible_keys().nth(1).is_some() || (annual && rows.is_empty() && last.drawn()) {
        let value = last.total().filter(|_| annual || last.whole()).unwrap_or_else(|| unread(MONTH_TOTAL_UNREAD));
        rows.insert(0, TipRow::of(TOTAL, &formatted(&value, model)).unit(model.spec().unit.as_deref()).strong());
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
    let mut said: Vec<(&RowKey, Said<'_>)> = model.visible_keys().filter(|key| model.role(key) != Role::Part).filter(|key| l.panels.is_none() || Some(*key) == nearest).filter_map(|key| Some((key, said_hovered(model, exact, key, h)?))).collect();
    let exact_read = exact.and_then(|e| e.read.as_ref().ok());
    let unheld = |key: &RowKey| exact_read.is_some_and(|r| !r.has_line(key));
    let stacked = model.spec().form != Form::Lines;
    let summed = stacked.then(|| match (model.spec().form == Form::Share, exact_read) {
        (true, _) => None,
        (false, Some(exact_read)) => Some(read_sum(model, exact_read, &said, h)),
        (false, None) => Some(stack_sum(model, &said, h)),
    });
    let ranged = said.iter().any(|(_, s)| s.range);
    if stacked {
        said.retain(|(key, s)| s.measured != Some(Fixed::ZERO) || crate::layout::drawn_in(model, key, l.window));
        said.reverse();
    } else {
        let now = l.playback.map_or(model.hour(), |(hour, _)| hour);
        let ranked = |key: &RowKey| match model.answer(key, now) {
            Some(Answer::At { value, .. }) => value.measured().map(Fixed::plotted),
            Some(Answer::Held { sum, exact, .. }) if sum.has_value() => Some(exact.map_or(sum.drawn_max(), |(_, hi)| hi.plotted())),
            _ => None,
        }
        .unwrap_or(f32::NEG_INFINITY);
        said.sort_by(|(a, _), (b, _)| ranked(b).total_cmp(&ranked(a)));
    }
    let wide: Vec<TipRow> = if stacked { fact_rows(exact_read.map_or(model, |read| &**read), "", h, false).collect() } else { Vec::new() };
    let mut labelled = widget_core::tooltip::Seen::new();
    for e in l.labels.iter().filter(|_| h == model.hour()).filter(|e| !e.value.truncated) {
        figure_seen(e, &mut labelled);
    }
    let on = l.hover.as_ref().and_then(|x| x.on.as_ref());
    if let Some(why) = (model.spec().form != Form::Lines).then(|| model.held_column(h)).flatten().and_then(composed) {
        widget_core::missing::met(why, None, Some(h));
    }
    let px = l.hover.as_ref().map_or(l.plot.x1, |x| x.px);
    let card = |said: &[(&RowKey, Said<'_>)]| {
        let shares = (model.spec().form == Form::Share).then(|| shares(model, said, h)).flatten();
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
                series_row(row, model, l, key)
            })
            .collect();
        let read = lines.first().and_then(|r| r.hour).filter(|&at| lines.iter().all(|r| r.hour == Some(at)));
        let mut rows = Vec::with_capacity(lines.len() + 1);
        if stacked {
            let total = match (&shares, summed.clone().flatten()) {
                (Some((_, total)), _) => Value::known(*total),
                (None, Some(total)) => total,
                (None, None) => stack_sum(model, said, h),
            };
            rows.push(TipRow::of(TOTAL, &formatted(&total, model)).unit(model.spec().unit.as_deref()).strong());
            rows.extend(wide.iter().cloned());
        }
        let add_facts = |rows: &mut Vec<TipRow>, key: Option<&RowKey>| {
            let source = exact_read.filter(|read| key.is_none_or(|k| read.has_line(k))).map_or(model, |read| &**read);
            let start = if key.is_some() { rows.len() - 1 } else { 0 };
            let readings = start..rows.len();
            for detail in fact_rows(source, key.map_or("", RowKey::as_str), h, key.is_some()) {
                if model.spec().sample.is_some_and(|count| rows[readings.clone()].iter_mut().any(|row| count.attach(row, &detail))) {
                    continue;
                }
                rows.push(detail);
            }
        };
        for ((key, _), row) in said.iter().zip(lines) {
            let row = row.about(series_fact(key));
            rows.push(if !stacked && Some(*key) == on { row.strong() } else { row });
            add_facts(&mut rows, Some(key));
        }
        if !stacked {
            add_facts(&mut rows, None);
        }
        let tip = Tooltip::new(model.spec().measure.to_string(), Some(read.unwrap_or(h)), rows, Rect::new(px, l.plot.y0, px + 1.0, l.plot.y1));
        Tooltip { title_seen: true, ..tip }.beyond(&labelled)
    };
    let tip = card(&said);
    let _ = ranged;
    let wanted = [on, model.spec().followed.as_ref()];
    let wanted = |part: &str| wanted.iter().flatten().any(|key| key.as_str() == part);
    let printed = tip.listed(l.tip_list);
    if pinned(&printed, l.tip_rows, wanted, 0).is_empty() {
        return Some(tip);
    }
    let natural: widget_core::hash::HashMap<&RowKey, usize> = said.iter().enumerate().map(|(at, (key, _))| (*key, at)).collect();
    let mut shown = tip;
    for more in 0..=printed.len() {
        let placed = pinned(&printed, l.tip_rows, wanted, more);
        if placed.is_empty() {
            break;
        }
        let class = |key: &RowKey| placed.iter().find(|(part, _)| &**part == key.as_str()).map_or((1, 0), |(_, class)| (0, *class));
        said.sort_by_key(|(key, _)| (class(key), natural.get(key).copied()));
        shown = card(&said);
        if pinned(&shown.listed(l.tip_list), l.tip_rows, wanted, 0).is_empty() {
            break;
        }
    }
    Some(shown)
}

fn pinned(printed: &[TipRow], most: usize, wanted: impl Fn(&str) -> bool, more: usize) -> Vec<(Arc<str>, u8)> {
    let Some(last) = most.checked_sub(1).filter(|&last| last > 0 && printed.len() > most) else { return Vec::new() };
    let mut groups: Vec<(Arc<str>, usize, usize)> = Vec::new();
    for (at, row) in printed.iter().enumerate() {
        match row.of.as_ref().filter(|of| of.field == FACT_SERIES).and_then(|of| of.part.clone()) {
            Some(part) => groups.push((part, at, 1)),
            None => {
                if let Some(group) = groups.last_mut().filter(|group| row.indent && group.1 + group.2 == at) {
                    group.2 += 1;
                }
            }
        }
    }
    let pulled: Vec<&(Arc<str>, usize, usize)> = groups.iter().filter(|group| group.1 >= last && wanted(&group.0)).collect();
    let Some(final_pull) = pulled.last() else { return Vec::new() };
    let need = pulled.iter().map(|group| group.2).sum::<usize>() + 1 - final_pull.2;
    let head = groups.first().map_or(0, |group| group.1);
    let mut kept: Vec<&(Arc<str>, usize, usize)> = groups.iter().filter(|group| group.1 < last).collect();
    while head + kept.iter().map(|group| group.2).sum::<usize>() + need > last
        && let Some(at) = kept.iter().rposition(|group| !wanted(&group.0))
    {
        kept.remove(at);
    }
    for _ in 0..more {
        let Some(at) = kept.iter().rposition(|group| !wanted(&group.0)) else { break };
        kept.remove(at);
    }
    kept.into_iter().map(|group| (group.0.clone(), 0)).chain(pulled.into_iter().map(|group| (group.0.clone(), 1))).collect()
}

fn said_row(model: &TimeChartModel, l: &ChartLayout, k: &RowKey) -> Option<TipRow> {
    let said = said_last(model, k)?;
    Some(series_row(TipRow::of(said.name.drawn, &said.text), model, l, k).at(said.at).about(series_fact(k)))
}

fn ended_row(model: &TimeChartModel, l: &ChartLayout, k: &RowKey) -> TipRow {
    let name = layout::name_of(model.name(k)).drawn;
    let last = last_before_ending(model, k).and_then(|((first, last), text)| Some((widget_core::date::format_within(first, last), TipRow::of(name.clone(), &text).figure()?.to_owned())));
    let value = last.map_or_else(|| TipValue::Text(String::new()), |(count, figure)| TipValue::WithCount { count, figure });
    series_row(TipRow::new(name, value), model, l, k)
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
        ChartTarget::Legend(k) if l.panels.is_some() => {
            let panels = l.panels.as_ref()?;
            widget_core::paint::legend_tip(&panels.entries, k.as_str(), panels.legend)
        }
        ChartTarget::Legend(k) => {
            let (_, entries, hits) = l.legend.as_ref()?;
            let (_, rect) = hits.iter().find(|(t, _)| t == target)?;
            widget_core::paint::legend_tip(entries, k.as_str(), *rect)
        }
        ChartTarget::Label(k) => {
            let said = said_last(model, k)?;
            let rows = vec![TipRow::of(said.label, &said.text).swatch(l.paints.line(model, k)).at(said.at).about(series_fact(k))];
            let tip = Tooltip::new(said.name.drawn, Some(said.at), rows, l.plot).art(model.art(k).filter(|a| a.is_flag()).cloned()).shown_at(model.hour());
            Some(match l.labels.iter().find(|e| &e.key == k) {
                Some(e) => tip.beyond(&label_seen(e)),
                None => tip,
            })
        }
        ChartTarget::LegendMore => {
            let (_, entries, hits) = l.legend.as_ref()?;
            let (_, rect) = hits.iter().find(|(t, _)| t == target)?;
            widget_core::paint::more_tip(entries, *rect)
        }
        ChartTarget::LabelMore => {
            let more = l.label_more.as_ref()?;
            let rows: Vec<TipRow> = more.keys.iter().map(|k| said_row(model, l, k).filter(|row| !row.value.is_missing()).unwrap_or_else(|| ended_row(model, l, k))).collect();
            Some(Tooltip::naming_all(rows, more.rect))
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
                    let value = m.cols[s.cols.0].recorded_total().unwrap_or_else(|| unread(MONTH_PART_UNREAD));
                    TipRow::of(m.slot_title(s), &formatted(&value, model))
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
