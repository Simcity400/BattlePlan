use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::Cell;
use widget_core::tooltip::{EXACT_VALUE, TipRow, TipValue, Tone, Tooltip};
use widget_core::{Ctx, Family, Input, Intent, Look, Out, Previous, Skeleton, TextValue};

use crate::layout::{self, BarTarget, BarsLayout, BarsState, Side, cell, formatted, name_of, share_text, unrecorded, value_at};
use crate::marks;
use crate::model::{BarsModel, Form};

pub struct Bars;

impl Family for Bars {
    type Model = BarsModel;
    type State = BarsState;
    type Layout = BarsLayout;
    type Target = BarTarget;

    const SKELETON: Skeleton = Skeleton::Rows;

    fn layout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>) -> BarsLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Bars>) -> BarsLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &BarsModel, layout: &BarsLayout, state: &BarsState, cx: &Ctx<'_>, out: &mut Out<BarTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &BarsModel, layout: &BarsLayout, state: &BarsState, input: &Input<BarTarget>, cx: &Ctx<'_>) -> (BarsState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(target) => {
                    let row = target.row();
                    if let Some(i) = model.rows.position(row)
                        && let Some(detail) = cell(&model.rows, i, layout.cols.action).text().and_then(TextValue::text)
                    {
                        intents.push(Intent::OpenDetail { detail: Arc::from(detail.as_str()), subject: row.0.clone() });
                    }
                }
                ListEvent::Menu { target, at } => {
                    intents.push(Intent::Menu { at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)), subject: target.map(|t| t.row().0.clone()) });
                }
            }
        }
        (BarsState { list }, intents)
    }

    fn pointed(model: &BarsModel, state: &BarsState, layout: &BarsLayout) -> Option<BarTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn settle(model: &BarsModel, layout: &BarsLayout, state: &BarsState) -> BarsState {
        BarsState { list: state.list.settled(&layout.rows(model)) }
    }

    fn tooltip(model: &BarsModel, layout: &BarsLayout, target: &BarTarget) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }
}

pub fn tooltip(model: &BarsModel, l: &BarsLayout, target: &BarTarget) -> Option<Tooltip> {
    let t = &model.rows;
    let c = &l.cols;
    let i = t.position(target.row())?;
    if !matches!(cell(t, i, c.section), Cell::Empty) {
        return None;
    }
    let label = |col: Option<usize>| col.map_or(String::new(), |k| t.columns()[k].label.to_string());
    let fmt = |col: Option<usize>| col.map(|k| t.columns()[k].format.clone()).unwrap_or_default();
    let mut rows = Vec::new();
    let mut title = cell(t, i, c.name).text().map(name_of).map(|f| f.drawn).unwrap_or_default();
    let anchor = l.index_of(model, target.row()).map_or(l.body, |r| l.row_rect(r));
    let figure = |col: Option<usize>| value_at(t, i, col).map(|v| formatted(v, &fmt(col)));
    let required = |col: Option<usize>| col.map(|_| formatted(&value_at(t, i, col).cloned().unwrap_or_else(unrecorded), &fmt(col)));
    match (model.spec.0.form, target) {
        (Form::Split, BarTarget::Opponent(_)) => {
            title = cell(t, i, c.opp_name).text().map(name_of).map(|f| f.drawn).unwrap_or_default();
            if let Some(f) = figure(c.opp_value) {
                rows.push(TipRow::new(label(c.opp_value), TipValue::of(&f)));
            }
        }
        (Form::Race | Form::Net | Form::Split, _) => {
            let value = if model.spec.0.form == Form::Split { figure(c.value) } else { required(c.value) };
            if let Some(f) = value {
                if matches!(f.look, Look::Figure | Look::Zero) && f.exact != f.drawn {
                    rows.push(TipRow::new(EXACT_VALUE, TipValue::Exact(f.exact.clone())));
                }
                rows.push(TipRow::new(label(c.value), TipValue::of(&f)));
            }
            if let Some(f) = figure(c.target) {
                rows.push(TipRow::new(label(c.target), TipValue::of(&f)));
            }
            for col in [c.inflow, c.outflow] {
                if let Some(f) = figure(col) {
                    rows.push(TipRow::new(label(col), TipValue::of(&f)));
                }
            }
            for &p in &c.parts {
                if let Some(v) = t.cell(i, p).value() {
                    let column = &t.columns()[p];
                    let f = formatted(v, &column.format);
                    let mut row = TipRow::new(column.label.to_string(), TipValue::of(&f));
                    if let Some(paint) = column.paint {
                        row = row.swatch(paint);
                    }
                    rows.push(row);
                }
            }
        }
        (Form::Shares | Form::Stacked, _) => {
            let whole = value_at(t, i, c.whole).cloned();
            if let Some(f) = required(c.whole) {
                rows.push(TipRow::new(label(c.whole), TipValue::of(&f)));
            }
            for &p in &c.parts {
                let Some(v) = t.cell(i, p).value() else { continue };
                let column = &t.columns()[p];
                let f = formatted(v, &column.format);
                let value = match (TipValue::of(&f), whole.as_ref().and_then(|w| share_text(v, w))) {
                    (TipValue::Exact(e), Some(s)) if matches!(s.look, Look::Figure | Look::Zero) => TipValue::Exact(format!("{e} ({})", s.exact)),
                    (TipValue::Exact(e), Some(s)) => {
                        TipValue::Partial { exact: format!("{e} ({})", s.exact), reason: s.reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default() }
                    }
                    (other, _) => other,
                };
                let mut row = TipRow::new(column.label.to_string(), value);
                if let Some(paint) = column.paint {
                    row = row.swatch(paint);
                }
                if matches!(target, BarTarget::Part(_, k) if **k == *column.key) {
                    row = row.tone(Tone::Positive);
                }
                rows.push(row);
            }
        }
        (Form::Paired | Form::StackedPair, _) => {
            for (col, side) in [(c.left, Side::Left), (c.right, Side::Right)] {
                if let Some(f) = required(col) {
                    let mut row = TipRow::new(label(col), TipValue::of(&f));
                    if matches!(target, BarTarget::Side(_, s) if *s == side) {
                        row = row.tone(Tone::Positive);
                    }
                    rows.push(row);
                }
            }
        }
    }
    if let Some(r) = cell(t, i, c.readout).text().and_then(TextValue::text) {
        rows.push(TipRow::new(label(c.readout), TipValue::Text(r.as_str().to_owned())));
    }
    let name_col = if matches!(target, BarTarget::Opponent(_)) { c.opp_name } else { c.name };
    if let Some(TextValue::Pending(reason)) = cell(t, i, name_col).text() {
        rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.as_str().to_owned())));
    }
    Some(Tooltip { title, hour: Some(model.hour), rows, note: None, anchor })
}
