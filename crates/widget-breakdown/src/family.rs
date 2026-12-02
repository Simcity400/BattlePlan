use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Out, Previous, Skeleton};

use crate::facts::{self, Cols, Tree};
use crate::layout::{self, BreakdownLayout, BreakdownState, Mark, Piece, printed};
use crate::marks;
use crate::model::{BreakdownModel, Form};

pub struct Breakdown;

impl Family for Breakdown {
    type Model = BreakdownModel;
    type State = BreakdownState;
    type Layout = BreakdownLayout;
    type Target = Piece;
    type Hover = Option<Piece>;

    const SKELETON: Skeleton = Skeleton::Ring;

    fn retime(_: &BreakdownModel, _: &BreakdownLayout, hour: i32) -> Option<crate::model::BreakdownDelta> {
        Some(crate::model::BreakdownDelta { hour: Some(hour), ..crate::model::BreakdownDelta::default() })
    }

    fn layout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>) -> BreakdownLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &BreakdownModel, next: Option<&BreakdownModel>, state: &BreakdownState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Breakdown>) -> BreakdownLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &BreakdownModel, layout: &BreakdownLayout, state: &BreakdownState, cx: &Ctx<'_>, out: &mut Out<Piece>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &BreakdownModel, layout: &BreakdownLayout, state: &BreakdownState, input: &Input<Piece>, cx: &Ctx<'_>) -> (BreakdownState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, &layout.rows(), &ListRules::of(cx));
        let mut next = BreakdownState { list, toggled: state.toggled.clone() };
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(Piece::Row(k)) if layout.expandable.contains(&k) => {
                    let open = layout.open.contains(&k);
                    if model.spec.0.form == Form::Ring {
                        next.toggled = vec![(k.clone(), !open)];
                        if let Some(d) = layout.expandable.first().filter(|d| **d != k) {
                            next.toggled.push((d.clone(), false));
                        }
                    } else {
                        next.toggled.retain(|(t, _)| *t != k);
                        next.toggled.push((k, !open));
                    }
                }
                ListEvent::Activate(_) => {}
                ListEvent::Menu { target, at } => {
                    let subject = match target {
                        Some(Piece::Row(k)) => Some(k.0.clone()),
                        _ => None,
                    };
                    intents.push(Intent::Menu { at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)), subject, hour: None });
                }
            }
        }
        (next, intents)
    }

    fn hover(state: &BreakdownState) -> Option<Piece> {
        state.list.hover.clone()
    }

    fn hovered(state: &BreakdownState, hover: Option<Piece>) -> BreakdownState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &BreakdownModel, _: &BreakdownLayout, _: &Option<Piece>, rest: &widget_core::Rest<Piece>) -> Option<Piece> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(_model: &BreakdownModel, state: &BreakdownState, layout: &BreakdownLayout) -> Option<Piece> {
        state.list.pointed(&layout.rows())
    }

    fn settle(model: &BreakdownModel, layout: &BreakdownLayout, state: &BreakdownState) -> BreakdownState {
        let mut toggled = state.toggled.clone();
        toggled.retain(|(k, _)| model.rows.position(k).is_some());
        BreakdownState { list: state.list.settled(&layout.rows()), toggled }
    }

    fn tooltip(model: &BreakdownModel, layout: &BreakdownLayout, target: &Piece, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }

    fn pinned(state: &BreakdownState, target: &Piece) -> bool {
        state.list.pinned.as_ref() == Some(target)
    }

    fn drawn(_model: &BreakdownModel, layout: &BreakdownLayout) -> Vec<Drawn> {
        let rows = layout.list.iter().flat_map(|l| l.rows.iter().flat_map(|r| r.marks.iter()));
        layout
            .picture
            .iter()
            .chain(rows)
            .filter_map(|m| match m {
                Mark::Shown { subject, fact, shown } => Some(Drawn { subject: subject.clone(), fact: (*fact).to_owned(), shown: *shown }),
                _ => None,
            })
            .collect()
    }
}

pub fn tooltip(model: &BreakdownModel, layout: &BreakdownLayout, target: &Piece) -> Option<Tooltip> {
    let t = &model.rows;
    let spec = &model.spec.0;
    let cols = Cols::of(t);
    let tree = Tree::of(t, &cols);
    let whole = facts::whole(t, &cols, &tree, spec);
    let anchor = layout.anchor(target);
    let unit = spec.unit.as_deref();
    let (title, rows, note) = match target {
        Piece::Whole => {
            let mut rows = whole.tip_rows(spec.comparison.as_ref().and_then(|c| c.note.as_deref()));
            if let Some(first) = rows.first_mut() {
                first.value = first.value.clone().unit(unit);
            }
            (spec.label.to_string(), rows, spec.period.as_ref().map(|p| facts::name_of(p).drawn))
        }
        Piece::Rest => {
            let rest = whole.rest.as_ref()?;
            (facts::REST.to_owned(), vec![TipRow::of(&*spec.label, &printed(rest, &spec.format)).unit(unit)], Some(facts::REST_REASON.to_owned()))
        }
        Piece::Row(k) => {
            let i = t.position(k)?;
            let mut it = facts::item(t, &cols, &tree, spec, &whole, i);
            let unshown = layout.picture.iter().chain(layout.list.iter().flat_map(|l| l.rows.iter().flat_map(|r| r.marks.iter()))).any(|m| matches!(m, Mark::Shown { subject, fact: "art", shown: widget_core::Shown::Missing } if **subject == *k.0));
            it.art = facts::art_of(t, &cols, i).filter(|_| unshown).map(|a| Arc::clone(&a.short));
            let mut rows = it.tip_rows(whole.withheld.as_ref());
            if let Some(first) = rows.first_mut() {
                first.value = first.value.clone().unit(unit);
                first.strong = true;
                first.swatch = t.cell(i, cols.paint).paint().filter(|_| tree.parent[i].is_none());
            }
            let kids = facts::shown_children(t, &cols, &tree, i);
            for (n, &kid) in kids.iter().enumerate() {
                let name = t.cell(kid, cols.name).text().map(|x| facts::name_of(x).drawn).unwrap_or_default();
                let v = facts::cell_value(t, kid, cols.value);
                let mut row = TipRow::of(name, &printed(&v, &spec.format)).unit(unit);
                row.indent = true;
                row.divider = n == 0;
                rows.push(row);
            }
            let note = match &spec.whole {
                widget_core::Value::Partial { bound: widget_core::Bound::AtLeast, reason, .. } => Some(reason.as_str().to_owned()),
                _ => tree.parent[i].and_then(|p| t.cell(p, cols.name).text()).map(|n| facts::name_of(n).drawn),
            };
            (facts::name_of(it.name).drawn, rows, note)
        }
    };
    Some(Tooltip::new(title, Some(model.hour), rows, anchor).note(note))
}
