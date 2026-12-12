use std::sync::Arc;

use scene_marks::Rect;
use crate::breakdown::{Breakdown, BreakdownState, Piece};
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::RowKey;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Button, Ctx, Drawn, Family, FrameControl, Hit, Input, Intent, Nav, Out, Previous, Shown, TextValue};

use crate::lanes::layout::Drag;
use crate::matrix::facts;
use crate::matrix::layout::{self, Dragging, MatrixLayout, MatrixState, MatrixTarget, drilled_model, parts_state};
use crate::matrix::marks;
use crate::matrix::model::{MCell, MatrixModel, col};

pub struct HeatMatrix;

pub const VALUE: &str = "Value";
pub const ORDER: &str = "countryOrder";
pub const SHOWN: &str = "countries";
const LEGEND: &str = "legend";
const ROW_ROOT: &str = "r:";
const COLUMN_ROOT: &str = "c:";

fn step_column(model: &MatrixModel, layout: &MatrixLayout, state: &MatrixState, right: bool) -> Option<MatrixState> {
    let focus = state.list.focus.as_ref()?;
    let row = focus.row()?.clone();
    let n = model.columns.len();
    let at = match focus {
        MatrixTarget::Cell(_, c) => model.columns.position(&RowKey(c.clone())),
        _ => None,
    };
    let next = match (at, right) {
        (None, true) if n > 0 => Some(0),
        (None, _) => None,
        (Some(c), true) => Some((c + 1).min(n - 1)),
        (Some(0), false) => None,
        (Some(c), false) => Some(c - 1),
    };
    let mut s = state.clone();
    s.list.keyboard = true;
    s.list.focus = Some(match next {
        Some(c) => {
            let g = &layout.geo;
            let x = c as f32 * g.cw;
            if x < s.scroll_x {
                s.scroll_x = x;
            } else if x + g.cw > s.scroll_x + g.grid.width() {
                s.scroll_x = x + g.cw - g.grid.width();
            }
            s.scroll_x = s.scroll_x.clamp(0.0, (g.extent_x - g.grid.width()).max(0.0));
            MatrixTarget::Cell(row, model.columns.rows()[c].key.0.clone())
        }
        None => MatrixTarget::Row(row),
    });
    Some(s)
}

fn tag_of(model: &MatrixModel, key: &RowKey) -> Arc<str> {
    let short = model.rows.position(key).and_then(|i| facts::row_head(model, i).short.map(Arc::from));
    short.unwrap_or_else(|| {
        let k = key.as_str();
        Arc::from(k.split_once('#').map_or(k, |(t, _)| t))
    })
}

fn pressed(input: &Input<MatrixTarget>, model: &MatrixModel, layout: &MatrixLayout) -> Option<Dragging> {
    let Input::Press { at, over: Some(hit), button: Button::Primary } = input else { return None };
    if model.rows.rows().get(1).is_none() {
        return None;
    }
    let (key, across, rect) = match &hit.target {
        MatrixTarget::Row(k) => (k.clone(), false, layout.head_rect(model, k)?),
        MatrixTarget::Column(c) => {
            let k = RowKey(c.clone());
            model.rows.position(&k)?;
            (k, true, layout.column_rect(model, c)?)
        }
        _ => return None,
    };
    let grab = if across { at.x - rect.x0 } else { at.y - rect.y0 };
    Some(Dragging { across, drag: Drag { key, from: *at, at: *at, grab, moved: false } })
}

fn piece_input(input: &Input<MatrixTarget>) -> Input<Piece> {
    let hit = |h: &Option<Hit<MatrixTarget>>| match h {
        Some(Hit { target: MatrixTarget::Part(p), rect, local }) => Some(Hit { target: p.clone(), rect: *rect, local: *local }),
        _ => None,
    };
    match input {
        Input::Move { at, over } => Input::Move { at: *at, over: hit(over) },
        Input::Leave => Input::Leave,
        Input::Press { at, over, button } => Input::Press { at: *at, over: hit(over), button: *button },
        Input::Release { at, over, button } => Input::Release { at: *at, over: hit(over), button: *button },
        Input::Wheel { at, delta, step } => Input::Wheel { at: *at, delta: *delta, step: *step },
        Input::Key { nav, mods, time_ms } => Input::Key { nav: *nav, mods: *mods, time_ms: *time_ms },
        Input::Focus { on } => Input::Focus { on: *on },
    }
}

fn left_drill(state: &MatrixState) -> MatrixState {
    MatrixState { drill: None, root: false, parts: BreakdownState::default(), list: widget_core::ListState::default(), ..state.clone() }
}

fn drills(model: &MatrixModel, row: &RowKey, column: &str) -> bool {
    model.spec.0.drill.is_some() && model.rows.position(row).is_some_and(|i| !facts::parts_of(model, i, column).is_empty())
}

impl Family for HeatMatrix {
    type Model = MatrixModel;
    type State = MatrixState;
    type Layout = MatrixLayout;
    type Target = MatrixTarget;
    type Hover = Option<MatrixTarget>;

    fn retime(_: &MatrixModel, _: &MatrixLayout, hour: i32) -> Option<crate::matrix::model::MatrixDelta> {
        Some(crate::matrix::model::MatrixDelta { hour: Some(hour), ..crate::matrix::model::MatrixDelta::default() })
    }

    fn layout(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>) -> MatrixLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &MatrixModel, next: Option<&MatrixModel>, state: &MatrixState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, HeatMatrix>) -> MatrixLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &MatrixModel, layout: &MatrixLayout, state: &MatrixState, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &MatrixModel, layout: &MatrixLayout, state: &MatrixState, input: &Input<MatrixTarget>, cx: &Ctx<'_>) -> (MatrixState, Vec<Intent>) {
        if let Some(d) = &layout.drilled {
            let (parts, intents) = <Breakdown as Family>::reduce(&d.model, &d.layout, &parts_state(state), &piece_input(input), cx);
            if parts.path.is_empty() && !state.root {
                return (left_drill(state), intents);
            }
            return (MatrixState { parts, ..state.clone() }, intents);
        }
        let shown = layout.model(model);
        if let Input::Key { nav: nav @ (Nav::Left | Nav::Right), .. } = input {
            return (step_column(shown, layout, state, *nav == Nav::Right).unwrap_or_else(|| state.clone()), Vec::new());
        }
        let rules = ListRules::of(cx);
        let mut s = state.clone();
        let mut intents = Vec::new();
        let mut dropped = false;
        match input {
            Input::Wheel { delta, .. } => {
                let g = &layout.geo;
                s.scroll_x = (s.scroll_x + delta.x).clamp(0.0, (g.extent_x - g.grid.width()).max(0.0));
            }
            Input::Move { at, .. } => {
                if let Some(d) = &mut s.drag {
                    d.drag.at = *at;
                    let moved = if d.across { at.x - d.drag.from.x } else { at.y - d.drag.from.y };
                    d.drag.moved |= moved.abs() > rules.click_slop;
                }
            }
            Input::Leave => s.drag = None,
            Input::Press { .. } => s.drag = pressed(input, shown, layout),
            Input::Release { .. } => {
                if let Some(d) = s.drag.take().filter(|d| d.drag.moved) {
                    let after = layout::layout(model, None, &MatrixState { drag: Some(d), ..state.clone() }, layout.geo.body, cx);
                    let order = after.shown_keys().to_vec();
                    intents.push(Intent::Rows { option: ORDER.into(), keys: order.iter().map(|k| k.0.clone()).collect() });
                    s.order = Some(order);
                    dropped = true;
                }
            }
            _ => {}
        }
        let (list, events) = s.list.reduce(input, &layout.rows(model), &rules);
        s.list = list;
        if matches!(s.list.focus, Some(MatrixTarget::Column(_) | MatrixTarget::Add | MatrixTarget::Legend(_))) {
            s.list.focus = None;
        }
        for e in events {
            match e {
                ListEvent::Menu { target, at } => intents.push(Intent::Menu {
                    at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)),
                    subject: target.and_then(|t| match t {
                        MatrixTarget::Column(c) => Some(c),
                        MatrixTarget::Row(k) | MatrixTarget::Cell(k, _) | MatrixTarget::Margin(k) | MatrixTarget::Remove(k) => Some(k.0),
                        MatrixTarget::Add | MatrixTarget::Part(_) | MatrixTarget::Legend(_) => None,
                    }),
                    hour: None,
                }),
                ListEvent::Activate(MatrixTarget::Cell(row, column)) if !dropped && drills(shown, &row, &column) => {
                    s = MatrixState { drill: Some((row, column)), root: false, parts: BreakdownState::default(), drag: None, ..s };
                    s.list = widget_core::ListState::default();
                }
                ListEvent::Activate(MatrixTarget::Remove(key)) => {
                    let keys = layout.shown_keys().iter().filter(|k| **k != key).map(|k| tag_of(shown, k));
                    let mut tags: Vec<Arc<str>> = Vec::new();
                    for t in keys {
                        if !tags.contains(&t) {
                            tags.push(t);
                        }
                    }
                    intents.push(Intent::Rows { option: SHOWN.into(), keys: tags });
                }
                ListEvent::Activate(MatrixTarget::Add) => intents.push(Intent::Control(FrameControl::Country)),
                ListEvent::Activate(MatrixTarget::Legend(id)) if widget_core::legend_toggle::is_more(&id) => s.legend_open = !s.legend_open,
                ListEvent::Activate(MatrixTarget::Legend(id)) => {
                    let ids: Vec<Arc<str>> = shown.spec.0.categories.iter().map(|c| c.key.clone()).collect();
                    intents.extend(widget_core::legend_toggle::intent(&shown.spec.0.hidden, &ids, &id));
                }
                ListEvent::Activate(_) => {}
            }
        }
        (s, intents)
    }

    fn hover(state: &MatrixState) -> Option<MatrixTarget> {
        if state.drill.is_some() { state.parts.list.hover.clone().map(MatrixTarget::Part) } else { state.list.hover.clone() }
    }

    fn hovered(state: &MatrixState, hover: Option<MatrixTarget>) -> MatrixState {
        let mut state = state.clone();
        if state.drill.is_some() {
            state.parts.list.hover = match hover {
                Some(MatrixTarget::Part(p)) => Some(p),
                _ => None,
            };
        } else {
            state.list.hover = hover;
        }
        state
    }

    fn rest(_: &MatrixModel, _: &MatrixLayout, _: &Option<MatrixTarget>, rest: &widget_core::Rest<MatrixTarget>) -> Option<MatrixTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &MatrixModel, state: &MatrixState, layout: &MatrixLayout) -> Option<MatrixTarget> {
        if let Some(d) = &layout.drilled {
            return <Breakdown as Family>::pointed(&d.model, &parts_state(state), &d.layout).map(MatrixTarget::Part);
        }
        if state.dragging() {
            return None;
        }
        state.list.pointed(&layout.rows(model)).filter(|t| !matches!(t, MatrixTarget::Remove(_) | MatrixTarget::Add | MatrixTarget::Legend(_)))
    }

    fn scroll(state: &mut MatrixState) -> Option<&mut widget_core::Scroll> {
        Some(if state.drill.is_some() { &mut state.parts.list.scroll } else { &mut state.list.scroll })
    }

    fn settle(model: &MatrixModel, layout: &MatrixLayout, state: &MatrixState) -> MatrixState {
        let mut s = state.clone();
        if let Some(d) = &layout.drilled {
            let parts = <Breakdown as Family>::settle(&d.model, &d.layout, &parts_state(state));
            return MatrixState { parts, ..s };
        }
        if s.drill.as_ref().is_some_and(|(r, c)| !s.root && !drills(model, r, c)) {
            s = left_drill(&s);
        }
        s.order = state.order.clone().filter(|keys| {
            let now: Vec<&RowKey> = model.rows.rows().iter().map(|r| &r.key).collect();
            keys.len() == now.len() && keys.iter().zip(&now).any(|(a, b)| a != *b) && keys.iter().all(|k| model.rows.position(k).is_some())
        });
        let g = &layout.geo;
        MatrixState { list: s.list.settled(&layout.rows(model)), scroll_x: s.scroll_x.clamp(0.0, (g.extent_x - g.grid.width()).max(0.0)), ..s }
    }

    fn pinned(state: &MatrixState, target: &MatrixTarget) -> bool {
        match target {
            MatrixTarget::Part(p) => state.parts.list.pinned.as_ref() == Some(p),
            _ => state.list.pinned.as_ref() == Some(target),
        }
    }

    fn natural(model: &MatrixModel, layout: &MatrixLayout, _: &MatrixState) -> Option<widget_core::natural::Natural> {
        (!marks::says_nothing(model, layout)).then_some(layout.geo.natural)
    }

    fn foot(model: &MatrixModel, state: &MatrixState, cx: &Ctx<'_>) -> widget_core::frame::Foot {
        drilled_model(model, state).map_or_else(widget_core::frame::Foot::default, |m| <Breakdown as Family>::foot(&m, &parts_state(state), cx))
    }

    fn back(model: Option<&MatrixModel>, state: &MatrixState) -> Option<widget_core::frame::Drill> {
        let m = drilled_model(model?, state)?;
        <Breakdown as Family>::back(Some(&m), &parts_state(state))
    }

    fn leave(state: &MatrixState) -> MatrixState {
        if state.root { state.clone() } else { left_drill(state) }
    }

    fn root_of(_: Option<&MatrixModel>, state: &MatrixState) -> Vec<String> {
        state.drill.as_ref().map(|(r, c)| vec![format!("{ROW_ROOT}{}", r.as_str()), format!("{COLUMN_ROOT}{c}")]).unwrap_or_default()
    }

    fn rooted(state: &MatrixState, root: &[String]) -> MatrixState {
        let row = root.iter().find_map(|t| t.strip_prefix(ROW_ROOT));
        let column = root.iter().find_map(|t| t.strip_prefix(COLUMN_ROOT));
        match (row, column) {
            (Some(r), Some(c)) => {
                let drill = Some((RowKey::from(r), Arc::from(c)));
                if state.root && state.drill == drill {
                    return state.clone();
                }
                MatrixState { drill, root: true, parts: BreakdownState::default(), ..state.clone() }
            }
            _ => state.clone(),
        }
    }

    fn part_not_recorded(model: &MatrixModel) -> Option<std::sync::Arc<str>> {
        use crate::matrix::model::Entry;
        fn entry(e: &Entry) -> Option<&widget_core::Value> {
            match e {
                Entry::Value(v) => Some(v),
                Entry::Word(_) | Entry::Category(_) => None,
            }
        }
        let shown = model.rows.rows().iter().flat_map(|r| r.cells.iter()).flat_map(|c| match c {
            MCell::Base(cell) => cell.value().into_iter().collect::<Vec<_>>(),
            MCell::Entry(e) => entry(e).into_iter().collect(),
            MCell::Entries(list) => list.iter().filter_map(|(_, e)| entry(e)).collect(),
            MCell::Facts(_) | MCell::Parts(_) => Vec::new(),
        });
        widget_core::frame::part_not_recorded(shown)
    }

    fn drawn(model: &MatrixModel, layout: &MatrixLayout) -> Vec<Drawn> {
        if let Some(d) = &layout.drilled {
            return <Breakdown as Family>::drawn(&d.model, &d.layout);
        }
        let _ = model;
        let mut out = Vec::new();
        for p in &layout.visible {
            let subject: Arc<str> = p.key.0.clone();
            out.push(Drawn { subject: subject.clone(), fact: "name".into(), shown: p.name_shown });
            if p.art_unshown.is_some() {
                out.push(Drawn { subject: subject.clone(), fact: "art".into(), shown: Shown::Missing });
            }
            if let Some(m) = &p.margin {
                out.push(Drawn { subject: subject, fact: "margin".into(), shown: m.shown });
            }
            for c in &p.cells {
                out.push(Drawn { subject: Arc::from(format!("{}/{}", p.key.as_str(), c.column)), fact: "cell".into(), shown: c.shown });
            }
        }
        if layout.legend_marks.ramp {
            out.extend(layout.legend.drawn().into_iter().map(|(fact, shown)| Drawn { subject: Arc::from(LEGEND), fact: fact.into(), shown }));
        }
        out
    }

    fn stops(_: &MatrixModel, layout: &MatrixLayout) -> Vec<(MatrixTarget, Rect)> {
        layout.legend_marks.hits.iter().map(|(rect, id, _)| (MatrixTarget::Legend(id.clone()), *rect)).collect()
    }

    fn tooltip(model: &MatrixModel, layout: &MatrixLayout, target: &MatrixTarget, posed: Option<Rect>) -> Option<Tooltip> {
        if let (Some(d), MatrixTarget::Part(p)) = (&layout.drilled, target) {
            return <Breakdown as Family>::tooltip(&d.model, &d.layout, p, posed);
        }
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }
}

fn pending_name(model: &MatrixModel, i: usize, rows: &mut Vec<TipRow>) {
    let name = model.rows.column(col::NAME).and_then(|c| model.rows.get(i, c)).map(MCell::base).and_then(|c| c.text());
    if let Some(TextValue::Pending(reason)) = name {
        rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.clone())));
    }
}

fn said(text: &str) -> TipRow {
    TipRow::new(text, TipValue::Text(String::new())).tone(widget_core::tooltip::Tone::Muted)
}

pub fn tooltip(model: &MatrixModel, layout: &MatrixLayout, target: &MatrixTarget) -> Option<Tooltip> {
    let model = layout.model(model);
    if let MatrixTarget::Legend(id) = target {
        return layout.legend_marks.more_tip().filter(|_| widget_core::legend_toggle::is_more(id));
    }
    if let MatrixTarget::Column(c) = target {
        let ci = model.columns.position(&RowKey(c.clone()))?;
        let head = facts::column_head(model, ci);
        let mut rows = Vec::new();
        if let Some(TextValue::Pending(reason)) = model.columns.column(col::NAME).and_then(|col| model.columns.get(ci, col)).and_then(|c| c.text()) {
            rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.clone())));
        }
        return Some(Tooltip::new(head.name.drawn, Some(model.hour), rows, layout.column_rect(model, c)?).art(head.art.cloned()));
    }
    let row = target.row()?;
    let i = model.rows.position(row)?;
    let mut rf = facts::row(model, i);
    rf.art = layout.placed(row).and_then(|p| p.art_unshown.clone());
    let (title, mut rows, anchor) = match target {
        MatrixTarget::Cell(_, c) => {
            let ci = model.columns.position(&RowKey(c.clone()))?;
            let cell = facts::cell(model, i, c);
            let to = facts::column_head(model, ci).name.drawn;
            let rows = if cell.own {
                vec![said(facts::OWN)]
            } else if cell.empty {
                vec![said(facts::NONE_BETWEEN)]
            } else if matches!(cell.said, facts::Said::Category(_)) {
                let tips = facts::cell_tips(model, i, c);
                if tips.is_empty() { vec![cell.tip(VALUE)] } else { tips }
            } else {
                let label = model.spec.0.figure.as_deref().map(|f| f.replace("{row}", &rf.head.name.drawn).replace("{column}", &to));
                let label = label.unwrap_or_else(|| model.spec.0.scale.unit.as_deref().unwrap_or(VALUE).to_owned());
                std::iter::once(cell.tip(&label)).chain(facts::cell_tips(model, i, c)).collect()
            };
            let title = format!("{} \u{2192} {to}", rf.head.name.drawn);
            (title, rows, layout.cell_rect(model, row, c)?)
        }
        MatrixTarget::Row(_) | MatrixTarget::Remove(_) => (rf.head.name.drawn.clone(), rf.tip_rows(), layout.head_rect(model, row)?),
        MatrixTarget::Margin(_) => (rf.head.name.drawn.clone(), rf.tip_rows(), layout.margin_rect(model, row)?),
        MatrixTarget::Column(_) | MatrixTarget::Add | MatrixTarget::Part(_) | MatrixTarget::Legend(_) => return None,
    };
    pending_name(model, i, &mut rows);
    Some(Tooltip::new(title, Some(model.hour), rows, anchor).art(rf.head.art.cloned()))
}
