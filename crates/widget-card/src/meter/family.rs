
use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Out, Previous, TextValue};

use crate::meter::facts::{cell, compose, heading, is_heading, name_of, text_of};
use crate::meter::layout::{self, MeterLayout, MeterState, MeterTarget};
use crate::meter::marks;
use crate::meter::model::MeterModel;

pub struct Meters;

impl Family for Meters {
    type Model = MeterModel;
    type State = MeterState;
    type Layout = MeterLayout;
    type Target = MeterTarget;
    type Hover = Option<MeterTarget>;

    fn retime(_: &MeterModel, _: &MeterLayout, hour: i32) -> Option<crate::meter::model::MeterDelta> {
        Some(crate::meter::model::MeterDelta { hour: Some(hour), ..crate::meter::model::MeterDelta::default() })
    }

    fn layout(model: &MeterModel, next: Option<&MeterModel>, state: &MeterState, body: Rect, cx: &Ctx<'_>) -> MeterLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &MeterModel, next: Option<&MeterModel>, state: &MeterState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, Meters>) -> MeterLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &MeterModel, layout: &MeterLayout, state: &MeterState, cx: &Ctx<'_>, out: &mut Out<MeterTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn expanded(state: &mut MeterState, on: bool) -> bool {
        std::mem::replace(&mut state.every, on) != on
    }

    fn reduce(model: &MeterModel, layout: &MeterLayout, state: &MeterState, input: &Input<MeterTarget>, cx: &Ctx<'_>) -> (MeterState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        let mut folded = state.folded.clone();
        let mut intents = Vec::new();
        for e in events {
            match e {
                ListEvent::Activate(target) => {
                    let row = target.row();
                    let Some(i) = model.rows.position(row) else { continue };
                    if is_heading(&model.rows, &layout.cols, i) {
                        if layout::foldable(&model.rows, &layout.cols, i) {
                            folded = MeterState { list: state.list.clone(), folded, every: state.every }.toggled(row).folded;
                        }
                        continue;
                    }
                    if let Some(detail) = cell(&model.rows, i, layout.cols.action).text().and_then(TextValue::text).filter(|detail| cx.offers(detail.as_str())) {
                        intents.push(Intent::OpenDetail(widget_core::family::Open::new(detail.as_str(), row.0.clone())));
                    }
                }
                ListEvent::Menu => intents.push(Intent::Control(widget_core::FrameControl::Menu)),
            }
        }
        (MeterState { list, folded, every: state.every }, intents)
    }

    fn hover(state: &MeterState) -> Option<MeterTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &MeterState, hover: Option<MeterTarget>) -> MeterState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &MeterModel, _: &MeterLayout, _: &Option<MeterTarget>, rest: &widget_core::Rest<MeterTarget>) -> Option<MeterTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &MeterModel, state: &MeterState, layout: &MeterLayout) -> Option<MeterTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn scroll(state: &mut MeterState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
    }

    fn settle(model: &MeterModel, layout: &MeterLayout, state: &MeterState) -> MeterState {
        MeterState { list: state.list.settled(&layout.rows(model)), folded: state.folded.clone(), every: state.every }
    }

    fn natural(_: &MeterModel, layout: &MeterLayout, _: &MeterState) -> Option<widget_core::natural::Natural> {
        (!layout.visible.is_empty()).then_some(layout.natural)
    }

    fn part_not_recorded(model: &MeterModel) -> Option<std::sync::Arc<str>> {
        widget_core::frame::part_not_recorded(model.rows.values())
    }

    fn not_recorded(model: &MeterModel) -> Option<std::sync::Arc<str>> {
        crate::family::dashes(model.rows.rows().iter().flat_map(|row| row.cells.iter()))
    }

    fn drawn(_model: &MeterModel, layout: &MeterLayout) -> Vec<Drawn> {
        layout.visible.iter().flat_map(|p| p.row.drawn(&p.key.0)).collect()
    }

    fn tooltip(model: &MeterModel, layout: &MeterLayout, target: &MeterTarget, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }

    fn resting(model: &MeterModel, layout: &MeterLayout, _: &MeterState) -> Option<MeterTarget> {
        layout.visible.iter().filter(|p| !p.heading).map(|p| MeterTarget::Row(p.key.clone())).find(|target| tooltip(model, layout, target).is_some_and(|tip| tip.adds()))
    }
}

pub fn tooltip(model: &MeterModel, l: &MeterLayout, target: &MeterTarget) -> Option<Tooltip> {
    let t = &model.rows;
    let i = t.position(target.row())?;
    if is_heading(t, &l.cols, i) {
        let placed = l.placed(target.row())?;
        if !placed.row.shortened() {
            return None;
        }
        let h = heading(t, &l.cols, i);
        let title = name_of(h.title?).drawn;
        let detail = [h.count, h.caption].into_iter().flatten().map(|value| text_of(value, "Detail").spoken).collect::<Vec<_>>().join(" · ");
        return Some(Tooltip::new(title, None, Vec::new(), l.row_rect(i)).sub((!detail.is_empty()).then_some(detail)));
    }
    let mut facts = compose(t, &l.cols, &model.spec.0, i);
    facts.unshown = l.placed(target.row()).map(|p| p.row.unshown.clone()).unwrap_or_default();
    let mut rows = facts.tip_rows();
    let printed = facts.printed().drawn;
    if l.placed(target.row()).is_some_and(|p| p.row.said.contains(&printed)) {
        let max = printed.contains(" / ");
        for row in rows.iter_mut().filter(|row| row.label == facts.value.label || (max && row.label == facts.max.label)) {
            row.seen = true;
        }
    }
    let named = |n: Option<&TextValue>| n.map(name_of);
    let (name, pair) = (named(facts.name), named(facts.pair));
    for (label, f) in [("Name", &name), ("Target", &pair)] {
        if let Some(f) = f.as_ref().filter(|f| f.look.is_missing() || f.reason.is_some()) {
            rows.insert(0, TipRow::of(label, f));
        }
    }
    let title = match (name, pair) {
        (Some(n), Some(p)) => format!("{} \u{2192} {}", n.drawn, p.drawn),
        (n, p) => n.or(p).map(|f| f.drawn).unwrap_or_default(),
    };
    let sub = facts.sub.map(|s| text_of(s, "Detail").spoken);
    let seen = l.placed(target.row()).map(|p| widget_core::tooltip::Seen::of(&p.row.said).at(model.hour));
    let tip = Tooltip::new(title, Some(model.hour), rows, l.row_rect(i)).pictures(facts.picture, facts.pair_picture).sub(sub);
    Some(match seen {
        Some(seen) => tip.beyond(&seen),
        None => tip,
    })
}
