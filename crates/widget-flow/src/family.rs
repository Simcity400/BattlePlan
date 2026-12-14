use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::Tooltip;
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
        layout.fixed.none.is_none().then_some(widget_core::natural::Natural::chart(layout.max_aspect))
    }

    fn reduce(model: &FlowModel, layout: &FlowLayout, state: &FlowState, input: &Input<FlowTarget>, cx: &Ctx<'_>) -> (FlowState, Vec<Intent>) {
        if matches!(input, Input::Wheel { .. }) {
            return (state.clone(), Vec::new());
        }
        let (mut list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        list.scroll = widget_core::Scroll::default();
        if matches!(list.focus, Some(FlowTarget::Legend(_))) {
            list.focus.clone_from(&state.list.focus);
        }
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
                ListEvent::Activate(FlowTarget::Node(End::Node(k))) => {
                    if let Some(into) = model.spec.0.drill.as_ref().and_then(|d| d.part(k.as_str())) {
                        intents.push(Intent::Drill(into.clone()));
                    }
                }
                ListEvent::Activate(FlowTarget::Node(End::Others(side))) => {
                    others = Some((side, others.filter(|(open, _)| *open == side).map_or(1, |(_, pages)| pages.saturating_add(1))));
                }
                ListEvent::Activate(_) => {}
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
            }
        }
        (FlowState { list, legend_open, others, ..state.clone() }, intents)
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

    fn running(state: &mut FlowState, on: bool) -> bool {
        std::mem::replace(&mut state.playing, on) != on
    }

    fn settle(model: &FlowModel, layout: &FlowLayout, state: &FlowState) -> FlowState {
        let order = crate::plan::settled_order(state.order.as_ref(), &layout.natural, state.playing);
        FlowState { list: state.list.settled(&layout.rows(model)), order: Some(order), ..state.clone() }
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

    fn drawn_view(model: &FlowModel, layout: &FlowLayout) -> Option<widget_core::ViewDrawn> {
        let cut = layout.plan.cut.filter(|&n| model.spec.0.top.is_some_and(|chosen| n < chosen))?;
        Some(widget_core::ViewDrawn { view: None, refused: Vec::new(), shown: Some(cut) })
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

    fn resting(model: &FlowModel, layout: &FlowLayout, _: &FlowState) -> Option<FlowTarget> {
        layout.nodes.iter().map(|node| node.target.clone()).find(|target| tooltip(model, layout, target).is_some_and(|tip| tip.adds()))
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
    let ix = Index::of(model, cols);
    let plan = &l.plan;
    let format = format_of(model, cols);
    let unshown = |t: &FlowTarget| l.placed(t).map(|p| p.unshown.clone()).unwrap_or_default();
    let seen = l.placed(target).map_or_else(widget_core::tooltip::Seen::new, |p| p.said.clone());
    let card = |title: String, rows| Tooltip::new(title, Some(model.hour), rows, anchor(l, target)).shown_at(model.hour).beyond(&seen);
    match target {
        FlowTarget::Node(End::Node(k)) => {
            let i = model.nodes.position(k)?;
            let mut f = compose_node(model, cols, &ix, i);
            f.unshown = unshown(target);
            Some(card(f.named().drawn, f.tip_rows(model)).art(f.art.cloned()))
        }
        FlowTarget::Node(end @ End::Others(_)) => {
            let e = &plan.entries[plan.position(end)?];
            let mut values = Vec::with_capacity(e.members.len());
            let mut rows = Vec::with_capacity(e.members.len() + 1);
            for i in e.members.iter().filter_map(|k| model.nodes.position(k)) {
                let f = compose_node(model, cols, &ix, i);
                values.push(f.figure().value().clone());
                rows.push(tip(&f.named().drawn, f.figure().text()).art(f.art.cloned()));
            }
            let total = crate::facts::summed(values.iter());
            rows.insert(0, tip(&model.nodes.columns()[cols.total].label, &widget_core::fact::printed_to_magnitude(&total, &format)).strong());
            Some(card(others_label(model, e.members.len()), rows))
        }
        FlowTarget::Legend(id) => l.fixed.legend.as_ref().and_then(|(rect, entries, _, _)| widget_core::paint::legend_tip(entries, id, l.fixed.legend_stops.iter().find(|(t, _)| t == target).map_or(*rect, |(_, r)| *r))),
        FlowTarget::Ribbon(a, b) => {
            let link = plan.links.iter().find(|x| &x.from == a && &x.to == b)?;
            let others = matches!(a, End::Others(_)) || matches!(b, End::Others(_));
            let (title_text, rows) = match (link.edges.as_slice(), others) {
                ([one], false) => {
                    let e = model.edges.position(one)?;
                    let f = compose_edge(model, cols, e);
                    let (from, to) = ends_named(model, cols, &f);
                    let rows = f.tip_rows(model.spec.0.unit.as_deref(), &l.striped_parts);
                    (title(model, &from.drawn, &to.drawn), rows)
                }
                (edges, _) => {
                    let amounts: Vec<widget_core::Value> = edges.iter().filter_map(|k| model.edges.position(k)).map(|e| crate::facts::amount_of(model, cols, e).clone()).collect();
                    let total = crate::facts::summed(amounts.iter());
                    let mut rows = vec![tip(&model.edges.columns()[cols.amount].label, &widget_core::fact::printed_to_magnitude(&total, &format)).unit(model.spec.0.unit.as_deref()).strong()];
                    for k in edges {
                        let Some(e) = model.edges.position(k) else { continue };
                        let f = compose_edge(model, cols, e);
                        let (from, to) = ends_named(model, cols, &f);
                        rows.push(tip(&title(model, &from.drawn, &to.drawn), f.amount.text()));
                    }
                    let titled = if others { format!("{} {}", edges.len(), crate::facts::PAIRS) } else { title(model, &end_name(model, cols, plan, a), &end_name(model, cols, plan, b)) };
                    (titled, rows)
                }
            };
            let mut tip = card(title_text, rows);
            if let (End::Node(from), End::Node(to)) = (a, b) {
                let art = |key| model.nodes.position(key).and_then(|i| model.nodes.cell(i, cols.art).art());
                tip = tip.pictures(art(from), art(to));
            }
            Some(tip)
        }
    }
}
