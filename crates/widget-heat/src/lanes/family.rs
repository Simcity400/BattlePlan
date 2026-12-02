use std::sync::Arc;

use scene_marks::Rect;
use widget_core::list::{ListEvent, ListRules};
use widget_core::model::Cell;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Ctx, Drawn, Family, Input, Intent, Out, Previous, Rows, Shown, Skeleton, TextValue};

use crate::lanes::facts;
use crate::lanes::layout::{self, LaneTarget, LanesLayout, LanesState};
use crate::lanes::marks;
use crate::lanes::model::{LanesModel, Run, col};

pub struct HeatLanes;

pub const VALUE: &str = "Value";
const LEGEND: &str = "legend";

impl Family for HeatLanes {
    type Model = LanesModel;
    type State = LanesState;
    type Layout = LanesLayout;
    type Target = LaneTarget;
    type Hover = Option<LaneTarget>;

    const SKELETON: Skeleton = Skeleton::Rows;

    fn layout(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>) -> LanesLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &LanesModel, next: Option<&LanesModel>, state: &LanesState, body: Rect, cx: &Ctx<'_>, previous: Previous<'_, HeatLanes>) -> LanesLayout {
        layout::relayout(model, next, state, body, cx, previous)
    }

    fn marks(model: &LanesModel, layout: &LanesLayout, state: &LanesState, cx: &Ctx<'_>, out: &mut Out<LaneTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(model: &LanesModel, layout: &LanesLayout, state: &LanesState, input: &Input<LaneTarget>, cx: &Ctx<'_>) -> (LanesState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, &layout.rows(model), &ListRules::of(cx));
        let intents = events
            .into_iter()
            .filter_map(|e| match e {
                ListEvent::Menu { target, at } => Some(Intent::Menu { at: at.map(|p| (p.x.round() as i32, p.y.round() as i32)), subject: target.map(|t| t.lane().0.clone()), hour: None }),
                ListEvent::Activate(LaneTarget::Run(_, start) | LaneTarget::Hole(_, start)) => Some(Intent::Seek { hour: start }),
                ListEvent::Activate(_) => None,
            })
            .collect();
        (LanesState { list }, intents)
    }

    fn hover(state: &LanesState) -> Option<LaneTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &LanesState, hover: Option<LaneTarget>) -> LanesState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &LanesModel, _: &LanesLayout, _: &Option<LaneTarget>, rest: &widget_core::Rest<LaneTarget>) -> Option<LaneTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(model: &LanesModel, state: &LanesState, layout: &LanesLayout) -> Option<LaneTarget> {
        state.list.pointed(&layout.rows(model))
    }

    fn settle(model: &LanesModel, layout: &LanesLayout, state: &LanesState) -> LanesState {
        LanesState { list: state.list.settled(&layout.rows(model)) }
    }

    fn pinned(state: &LanesState, target: &LaneTarget) -> bool {
        state.list.pinned.as_ref() == Some(target)
    }

    fn drawn(model: &LanesModel, layout: &LanesLayout) -> Vec<Drawn> {
        let _ = model;
        let mut out = Vec::new();
        for p in layout.visible.iter().filter(|p| p.section.is_none()) {
            let subject: Arc<str> = p.key.0.clone();
            out.push(Drawn { subject: subject.clone(), fact: "name".into(), shown: p.name_shown });
            if p.art_unshown.is_some() {
                out.push(Drawn { subject: subject.clone(), fact: "art".into(), shown: Shown::Missing });
            }
            for t in p.done.iter().chain(&p.live).filter(|t| t.part == 0) {
                let fact = match &t.target {
                    LaneTarget::Run(_, s) => format!("run {s}"),
                    LaneTarget::Hole(_, s) => format!("hole {s}"),
                    _ => continue,
                };
                out.push(Drawn { subject: subject.clone(), fact, shown: t.shown });
            }
            if let Some(r) = &p.readout {
                out.push(Drawn { subject: subject.clone(), fact: "readout".into(), shown: r.shown });
            }
        }
        if layout.legend_marks.ramp {
            out.extend(layout.legend.drawn().into_iter().map(|(fact, shown)| Drawn { subject: Arc::from(LEGEND), fact: fact.into(), shown }));
        }
        out
    }

    fn tooltip(model: &LanesModel, layout: &LanesLayout, target: &LaneTarget, _: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target)
    }
}

pub fn tooltip(model: &LanesModel, layout: &LanesLayout, target: &LaneTarget) -> Option<Tooltip> {
    let i = layout.rows(model).position(target)?;
    let name = facts::lane_name(model, i);
    let label = model.spec.0.scale.unit.as_deref().unwrap_or(VALUE);
    let runs: Vec<&Run> = layout.index.runs(model, target.lane()).collect();
    let mut rows = match target {
        LaneTarget::Run(_, start) => {
            let run = runs.iter().find(|r| r.start == *start)?;
            let mut rows = facts::tile(model, &run.tile).tips(label);
            rows.push(facts::when(run.start, run.last(model.hour)));
            rows
        }
        LaneTarget::Hole(_, start) => {
            let (a, b, why) = facts::uncovered(model, &runs).into_iter().find(|(a, ..)| a == start)?;
            vec![TipRow::new(label, TipValue::NotRecorded(why.map_or(facts::UNCOVERED, |r| r.as_str()).to_owned())), facts::when(a, b)]
        }
        LaneTarget::Lane(_) | LaneTarget::Readout(_) => match facts::at_hour(model, &runs, model.hour) {
            Some(run) => {
                let mut rows = facts::tile(model, &run.tile).tips(label);
                rows.push(facts::when(run.start, run.last(model.hour)));
                rows
            }
            None => vec![TipRow::new(label, TipValue::NotRecorded(facts::missing_at(model, model.hour).to_owned()))],
        },
    };
    if let Some(a) = layout.placed(target.lane()).and_then(|p| p.art_unshown.clone()) {
        rows.push(TipRow::new("Picture", TipValue::NotRecorded(format!("{a} {}", widget_core::art::ART_UNSHOWN))));
    }
    if let Some(TextValue::Pending(reason)) = model.lanes.column(col::NAME).and_then(|c| model.lanes.get(i, c)).and_then(Cell::text) {
        rows.insert(0, TipRow::new("Name", TipValue::Pending(reason.as_str().to_owned())));
    }
    let anchor = layout.lane_rect(model, target.lane()).unwrap_or(layout.geo.body);
    Some(Tooltip::new(name.drawn, Some(model.hour), rows, anchor))
}
