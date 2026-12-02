use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Look, Out, Previous, Skeleton};

use crate::facts::{Cols, Index, compose_edge, compose_node, ends_named, format_of, others_label, tip, title};
use crate::layout::{self, FlowLayout, FlowState, FlowTarget, end_name};
use crate::marks;
use crate::model::FlowModel;
use crate::plan::End;

pub struct Flow;

pub const OTHERS: &str = "flow:others";

impl Family for Flow {
    type Model = FlowModel;
    type State = FlowState;
    type Layout = FlowLayout;
    type Target = FlowTarget;
    type Hover = Option<FlowTarget>;

    const SKELETON: Skeleton = Skeleton::Rows;

    fn retime(_: &FlowModel, _: &FlowLayout, hour: i32) -> Option<crate::model::FlowDelta> {
        Some(crate::model::FlowDelta { hour: Some(hour), ..crate::model::FlowDelta::default() })
    }

    fn layout(model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect, cx: &Ctx<'_>) -> FlowLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &FlowModel, next: Option<&FlowModel>, state: &FlowState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Flow>) -> FlowLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &FlowModel, layout: &FlowLayout, state: &FlowState, cx: &Ctx<'_>, out: &mut Out<FlowTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &FlowModel, layout: &FlowLayout, state: &FlowState, input: &Input<FlowTarget>, cx: &Ctx<'_>) -> (FlowState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(FlowTarget::Node(End::Node(k))) => {
                    if let Some(i) = model.nodes.position(&k)
                        && let Some(tag) = model.nodes.cell(i, layout.cols.country).text().and_then(widget_core::TextValue::text)
                    {
                        intents.push(Intent::ShowCountry { tag: Arc::from(tag.as_str()) });
                    }
                }
                ListEvent::Activate(target @ FlowTarget::Node(End::Others(_))) => {
                    if let Some(facts) = tooltip(model, layout, &target) {
                        let anchor = facts.anchor;
                        intents.push(Intent::OpenDetail(widget_core::family::Open::new(OTHERS, target.id()).with_facts(facts).from(anchor)));
                    }
                }
                ListEvent::Activate(_) => {}
                ListEvent::Menu { target, at } => {
                    intents.push(Intent::Menu { at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)), subject: target.map(|t| t.id()), hour: None });
                }
            }
        }
        (FlowState { list }, intents)
    }

    fn hover(state: &FlowState) -> Option<FlowTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &FlowState, hover: Option<FlowTarget>) -> FlowState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &FlowModel, _: &FlowLayout, _: &Option<FlowTarget>, rest: &widget_core::Rest<FlowTarget>) -> Option<FlowTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &FlowModel, state: &FlowState, layout: &FlowLayout) -> Option<FlowTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn settle(model: &FlowModel, layout: &FlowLayout, state: &FlowState) -> FlowState {
        FlowState { list: state.list.settled(&layout.rows(model)) }
    }

    fn pinned(state: &FlowState, target: &FlowTarget) -> bool {
        state.list.pinned.as_ref() == Some(target)
    }

    fn drawn(_model: &FlowModel, layout: &FlowLayout) -> Vec<Drawn> {
        layout::drawn(layout)
    }

    fn tooltip(model: &FlowModel, layout: &FlowLayout, target: &FlowTarget, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }
}

fn anchor(l: &FlowLayout, target: &FlowTarget) -> Rect {
    let r = match l.placed(target) {
        Some(p) => p.sem.rect,
        None => l.stops.iter().find(|s| &s.target == target).map_or(Rect::new(l.body.x0, 0.0, l.body.x1, 0.0), |s| Rect::new(l.body.x0, s.span.0, l.body.x1, s.span.0 + s.span.1)),
    };
    r.translate(0.0, l.offset())
}

pub fn tooltip(model: &FlowModel, l: &FlowLayout, target: &FlowTarget) -> Option<Tooltip> {
    let cols = Cols::of(model);
    let ix = Index::of(model, &cols);
    let plan = &l.plan;
    let format = format_of(model, &cols);
    let unshown = |t: &FlowTarget| l.placed(t).map(|p| p.unshown.clone()).unwrap_or_default();
    let (title_text, rows) = match target {
        FlowTarget::Node(End::Node(k)) => {
            let i = model.nodes.position(k)?;
            let mut f = compose_node(model, &cols, &ix, i);
            f.unshown = unshown(target);
            (f.named().drawn, f.tip_rows(model))
        }
        FlowTarget::Node(end @ End::Others(_)) => {
            let e = &plan.entries[plan.position(end)?];
            let reads: Vec<(String, widget_core::Formatted)> = e
                .members
                .iter()
                .filter_map(|k| model.nodes.position(k))
                .map(|i| {
                    let f = compose_node(model, &cols, &ix, i);
                    (f.named().drawn, f.figure().text().clone())
                })
                .collect();
            let total = crate::facts::summed(e.members.iter().filter_map(|k| model.nodes.position(k)).map(|i| compose_node(model, &cols, &ix, i).figure().value().clone()).collect::<Vec<_>>().iter());
            let mut rows = vec![tip(&model.nodes.columns()[cols.total].label, &widget_core::fact::printed(&total, &format))];
            if let Some((_, r)) = plan.unsure.iter().find(|(s, _)| *s == e.side) {
                rows.push(TipRow::new(layout::MEMBERSHIP, TipValue::NotRecorded(r.as_str().to_owned())));
            }
            rows.extend(reads.iter().map(|(n, f)| TipRow { indent: true, ..tip(n, f) }));
            (others_label(model, e.members.len()), rows)
        }
        FlowTarget::Ribbon(a, b) => {
            let link = plan.links.iter().find(|x| &x.from == a && &x.to == b)?;
            let others = matches!(a, End::Others(_)) || matches!(b, End::Others(_));
            match (link.edges.as_slice(), others) {
                ([one], false) => {
                    let e = model.edges.position(one)?;
                    let f = compose_edge(model, &cols, e);
                    let (from, to) = ends_named(model, &cols, &f);
                    let mut rows = f.tip_rows();
                    for (label, n) in [("From name", &from), ("To name", &to)] {
                        if n.look.is_missing() || matches!(n.look, Look::Partial | Look::AtLeast) {
                            rows.push(tip(label, n));
                        }
                    }
                    (title(model, &from.drawn, &to.drawn), rows)
                }
                (edges, _) => {
                    let amounts: Vec<widget_core::Value> = edges.iter().filter_map(|k| model.edges.position(k)).map(|e| crate::facts::amount_of(model, &cols, e).clone()).collect();
                    let total = crate::facts::summed(amounts.iter());
                    let mut rows = vec![tip(&model.edges.columns()[cols.amount].label, &widget_core::fact::printed(&total, &format))];
                    for k in edges {
                        let Some(e) = model.edges.position(k) else { continue };
                        let f = compose_edge(model, &cols, e);
                        let (from, to) = ends_named(model, &cols, &f);
                        rows.push(TipRow { indent: true, ..tip(&title(model, &from.drawn, &to.drawn), f.amount.text()) });
                    }
                    (title(model, &end_name(model, &cols, plan, a), &end_name(model, &cols, plan, b)), rows)
                }
            }
        }
    };
    let rows = if rows.is_empty() { vec![TipRow::new("", TipValue::Text(String::new()))] } else { rows };
    Some(Tooltip::new(title_text, Some(model.hour), rows, anchor(l, target)))
}
