use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::RowKey;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Nav, Out, Previous, Rows, Shown, TextValue};

use crate::matrix::facts;
use crate::matrix::layout::{self, MatrixLayout, MatrixState, MatrixTarget};
use crate::matrix::marks;
use crate::matrix::model::{MCell, MatrixModel, col};

pub struct HeatMatrix;

pub const VALUE: &str = "Value";
const LEGEND: &str = "legend";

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
        if let Input::Key { nav: nav @ (Nav::Left | Nav::Right), .. } = input {
            return (step_column(model, layout, state, *nav == Nav::Right).unwrap_or_else(|| state.clone()), Vec::new());
        }
        let mut s = state.clone();
        if let Input::Wheel { delta, .. } = input {
            let g = &layout.geo;
            s.scroll_x = (s.scroll_x + delta.x).clamp(0.0, (g.extent_x - g.grid.width()).max(0.0));
        }
        let (list, events) = s.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        s.list = list;
        if matches!(s.list.focus, Some(MatrixTarget::Column(_) | MatrixTarget::Legend(_))) {
            s.list.focus = None;
        }
        if events.iter().any(|e| matches!(e, ListEvent::Activate(MatrixTarget::Legend(id)) if widget_core::legend_toggle::is_more(id))) {
            s.legend_open = !s.legend_open;
        }
        let intents = events
            .into_iter()
            .filter_map(|e| match e {
                ListEvent::Menu { target, at } => Some(Intent::Menu {
                    at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)),
                    subject: target.map(|t| match t {
                        MatrixTarget::Column(c) | MatrixTarget::Legend(c) => c,
                        MatrixTarget::Row(k) | MatrixTarget::Cell(k, _) | MatrixTarget::Margin(k) => k.0,
                    }),
                    hour: None,
                }),
                ListEvent::Activate(MatrixTarget::Legend(id)) => {
                    let ids: Vec<Arc<str>> = model.spec.0.categories.iter().map(|c| c.key.clone()).collect();
                    widget_core::legend_toggle::intent(&model.spec.0.hidden, &ids, &id)
                }
                ListEvent::Activate(_) => None,
            })
            .collect();
        (s, intents)
    }

    fn hover(state: &MatrixState) -> Option<MatrixTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &MatrixState, hover: Option<MatrixTarget>) -> MatrixState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &MatrixModel, _: &MatrixLayout, _: &Option<MatrixTarget>, rest: &widget_core::Rest<MatrixTarget>) -> Option<MatrixTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &MatrixModel, state: &MatrixState, layout: &MatrixLayout) -> Option<MatrixTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn settle(model: &MatrixModel, layout: &MatrixLayout, state: &MatrixState) -> MatrixState {
        let g = &layout.geo;
        MatrixState { list: state.list.settled(&layout.rows(model)), scroll_x: state.scroll_x.clamp(0.0, (g.extent_x - g.grid.width()).max(0.0)), legend_open: state.legend_open }
    }

    fn pinned(state: &MatrixState, target: &MatrixTarget) -> bool {
        state.list.pinned.as_ref() == Some(target)
    }

    fn drawn(model: &MatrixModel, layout: &MatrixLayout) -> Vec<Drawn> {
        let _ = model;
        let mut out = Vec::new();
        for p in &layout.visible {
            let subject: Arc<str> = p.key.0.clone();
            out.push(Drawn { subject: subject.clone(), fact: "name".into(), shown: p.name_shown });
            if p.art_unshown.is_some() {
                out.push(Drawn { subject: subject.clone(), fact: "art".into(), shown: Shown::Missing });
            }
            if let Some(m) = &p.margin {
                out.push(Drawn { subject: subject.clone(), fact: "margin".into(), shown: m.shown });
            }
            if let Some((_, _, shown)) = &p.trailing {
                out.push(Drawn { subject: subject.clone(), fact: "trailing".into(), shown: *shown });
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

    fn tooltip(model: &MatrixModel, layout: &MatrixLayout, target: &MatrixTarget, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }
}

fn pending_name(model: &MatrixModel, i: usize, rows: &mut Vec<TipRow>) {
    let name = model.rows.column(col::NAME).and_then(|c| model.rows.get(i, c)).map(MCell::base).and_then(|c| c.text());
    if let Some(TextValue::Pending(reason)) = name {
        rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.clone())));
    }
}

pub fn tooltip(model: &MatrixModel, layout: &MatrixLayout, target: &MatrixTarget) -> Option<Tooltip> {
    if matches!(target, MatrixTarget::Legend(_)) {
        return None;
    }
    if let MatrixTarget::Column(c) = target {
        let ci = model.columns.position(&RowKey(c.clone()))?;
        let head = facts::column_head(model, ci);
        let mut rows = Vec::new();
        if let Some(short) = head.short.filter(|s| *s != head.name.drawn) {
            rows.push(TipRow::new("Tag", TipValue::Text(short.to_owned())));
        }
        if let Some((_, group)) = head.group {
            rows.push(TipRow::new("Group", TipValue::Text(group.to_owned())));
        }
        if let Some(TextValue::Pending(reason)) = model.columns.column(col::NAME).and_then(|col| model.columns.get(ci, col)).and_then(|c| c.text()) {
            rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.clone())));
        }
        return Some(Tooltip::new(head.name.drawn, Some(model.hour), rows, layout.column_rect(model, c)?));
    }
    let row = target.row()?;
    let i = layout.rows(model).position(target)?;
    let mut rf = facts::row(model, i);
    rf.art = layout.placed(row).and_then(|p| p.art_unshown.clone());
    let (title, mut rows, anchor) = match target {
        MatrixTarget::Cell(_, c) => {
            let ci = model.columns.position(&RowKey(c.clone()))?;
            let cell = facts::cell(model, i, c);
            let label = model.spec.0.scale.unit.as_deref().unwrap_or(VALUE);
            let mut rows = vec![cell.tip(label)];
            if let (true, Some(own)) = (cell.own, &model.spec.0.own) {
                rows.push(TipRow::new(facts::OWN, TipValue::Text(own.to_string())));
            }
            rows.extend(facts::cell_tips(model, i, c));
            let title = format!("{} → {}", rf.head.name.drawn, facts::column_head(model, ci).name.drawn);
            (title, rows, layout.cell_rect(model, row, c)?)
        }
        MatrixTarget::Row(_) => (rf.head.name.drawn.clone(), rf.tip_rows(), layout.head_rect(model, row)?),
        MatrixTarget::Margin(_) => (rf.head.name.drawn.clone(), rf.tip_rows(), layout.margin_rect(model, row)?),
        MatrixTarget::Column(_) | MatrixTarget::Legend(_) => unreachable!(),
    };
    pending_name(model, i, &mut rows);
    Some(Tooltip::new(title, Some(model.hour), rows, anchor))
}
