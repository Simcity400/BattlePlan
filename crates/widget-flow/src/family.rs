use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Out, Previous};

use crate::facts::{Index, compose_edge, compose_node, ends_named, format_of, others_label, tip, title};
use crate::layout::{self, FlowLayout, FlowState, FlowTarget, end_name};
use crate::marks;
use crate::model::FlowModel;
use crate::plan::End;

pub struct Flow;


impl Family for Flow {
    type Model = FlowModel;
    type State = FlowState;
    type Layout = FlowLayout;
    type Target = FlowTarget;
    type Hover = Option<FlowTarget>;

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

    fn natural(_: &FlowModel, layout: &FlowLayout, _: &FlowState) -> Option<widget_core::natural::Natural> {
        layout.fixed.none.is_none().then_some(widget_core::natural::Natural::FILLS)
    }

    fn reduce(model: &FlowModel, layout: &FlowLayout, state: &FlowState, input: &Input<FlowTarget>, cx: &Ctx<'_>) -> (FlowState, Vec<Intent>) {
        if matches!(input, Input::Wheel { .. }) {
            return (state.clone(), Vec::new());
        }
        let (mut list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        list.scroll = widget_core::Scroll::default();
        let mut legend_open = state.legend_open;
        let mut others = state.others;
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(FlowTarget::Legend(id)) if widget_core::legend_toggle::is_more(&id) => legend_open = !legend_open,
                ListEvent::Activate(FlowTarget::Legend(id)) => {
                    let ids = layout.fixed.legend.as_ref().map(|(_, entries, ..)| widget_core::legend_toggle::ids(entries)).unwrap_or_default();
                    intents.extend(widget_core::legend_toggle::intent(&model.spec.0.hidden, &ids, &id));
                }
                ListEvent::Activate(FlowTarget::Node(End::Node(k))) if model.spec.0.drill.as_ref().and_then(|d| d.part(k.as_str())).is_some() => {
                    if let Some(into) = model.spec.0.drill.as_ref().and_then(|d| d.part(k.as_str())) {
                        intents.push(Intent::Drill(into.clone()));
                    }
                }
                ListEvent::Activate(FlowTarget::Node(End::Node(k))) => {
                    if let Some(i) = model.nodes.position(&k)
                        && let Some(tag) = model.nodes.cell(i, layout.cols.country).text().and_then(widget_core::TextValue::text)
                    {
                        intents.push(Intent::ShowCountry { tag: Arc::from(tag.as_str()) });
                    }
                }
                ListEvent::Activate(FlowTarget::Node(End::Others(side))) => {
                    others = Some((side, others.filter(|(open, _)| *open == side).map_or(1, |(_, pages)| pages.saturating_add(1))));
                }
                ListEvent::Activate(_) => {}
                ListEvent::Menu { target, at } => {
                    intents.push(Intent::Menu { at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)), subject: target.map(|t| t.id()), hour: None });
                }
            }
        }
        (FlowState { list, legend_open, others }, intents)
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
        FlowState { list: state.list.settled(&layout.rows(model)), ..state.clone() }
    }

    fn drillable(model: &FlowModel) -> Option<&widget_core::Drillable> {
        model.spec.0.drill.as_ref()
    }

    fn back(model: Option<&FlowModel>, state: &FlowState) -> Option<widget_core::Drill> {
        let others = model.map_or("", |model| &*model.spec.0.others);
        state.others.map(|_| widget_core::Drill { title: None, suffix: format!(" \u{b7} {others}"), parent: None, path: vec![others.to_owned()] })
    }

    fn leave(state: &FlowState) -> FlowState {
        FlowState { others: None, ..state.clone() }
    }

    fn foot(model: &FlowModel, _: &FlowState, _: &Ctx<'_>) -> widget_core::frame::Foot {
        widget_core::frame::Foot::total(model.spec.0.foot.clone())
    }

    fn part_not_recorded(model: &FlowModel) -> Option<std::sync::Arc<str>> {
        widget_core::frame::part_not_recorded(model.nodes.values().chain(model.edges.values()))
    }

    fn drawn(_model: &FlowModel, layout: &FlowLayout) -> Vec<Drawn> {
        layout::drawn(layout)
    }

    fn stops(_: &FlowModel, layout: &FlowLayout) -> Vec<(FlowTarget, Rect)> {
        layout.fixed.legend_stops.clone()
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
    let cols = &l.cols;
    let ix = Index::of(model, &cols);
    let plan = &l.plan;
    let format = format_of(model, &cols);
    let unshown = |t: &FlowTarget| l.placed(t).map(|p| p.unshown.clone()).unwrap_or_default();
    let (title_text, rows) = match target {
        FlowTarget::Node(End::Node(k)) => {
            let i = model.nodes.position(k)?;
            let mut f = compose_node(model, &cols, &ix, i);
            f.unshown = unshown(target);
            let art = f.art.cloned();
            let rows = f.tip_rows(model);
            let rows = if rows.is_empty() { vec![TipRow::new("", TipValue::Text(String::new()))] } else { rows };
            return Some(Tooltip::new(f.named().drawn, Some(model.hour), rows, anchor(l, target)).art(art));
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
            let mut rows = vec![tip(&model.nodes.columns()[cols.total].label, &widget_core::fact::printed_to_magnitude(&total, &format))];
            rows.extend(reads.iter().map(|(n, f)| TipRow { indent: true, ..tip(n, f) }));
            (others_label(model, e.members.len()), rows)
        }
        FlowTarget::Legend(id) => return l.fixed.legend.as_ref().filter(|_| widget_core::legend_toggle::is_more(id)).and_then(|(rect, entries, _, _)| widget_core::paint::more_tip(entries, *rect)),
        FlowTarget::Ribbon(a, b) => {
            let link = plan.links.iter().find(|x| &x.from == a && &x.to == b)?;
            let others = matches!(a, End::Others(_)) || matches!(b, End::Others(_));
            match (link.edges.as_slice(), others) {
                ([one], false) => {
                    let e = model.edges.position(one)?;
                    let f = compose_edge(model, &cols, e);
                    let (from, to) = ends_named(model, &cols, &f);
                    let rows = f.tip_rows(model.spec.0.unit.as_deref());
                    (title(model, &from.drawn, &to.drawn), rows)
                }
                (edges, _) => {
                    let amounts: Vec<widget_core::Value> = edges.iter().filter_map(|k| model.edges.position(k)).map(|e| crate::facts::amount_of(model, &cols, e).clone()).collect();
                    let total = crate::facts::summed(amounts.iter());
                    let mut rows = vec![tip(&model.edges.columns()[cols.amount].label, &widget_core::fact::printed_to_magnitude(&total, &format)).unit(model.spec.0.unit.as_deref())];
                    for k in edges {
                        let Some(e) = model.edges.position(k) else { continue };
                        let f = compose_edge(model, &cols, e);
                        let (from, to) = ends_named(model, &cols, &f);
                        rows.push(TipRow { indent: true, ..tip(&title(model, &from.drawn, &to.drawn), f.amount.text()) });
                    }
                    let titled = if others { format!("{} {}", edges.len(), crate::facts::PAIRS) } else { title(model, &end_name(model, &cols, plan, a), &end_name(model, &cols, plan, b)) };
                    (titled, rows)
                }
            }
        }
    };
    let rows = if rows.is_empty() { vec![TipRow::new("", TipValue::Text(String::new()))] } else { rows };
    Some(Tooltip::new(title_text, Some(model.hour), rows, anchor(l, target)))
}
