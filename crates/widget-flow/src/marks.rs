use std::hash::Hash;

use scene_marks::{BandStyle, ClipId, Color, Key, Node, Point, Reach, Rect, RectStyle, Role, Tint};
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Eased, Leave, Out, Phases, Slide};
use widget_core::paint::{focus_ring, hover_paced, hover_slot, legend_at, legend_places};
use widget_core::states::{Nothing, nothing};

use crate::layout::{FlowLayout, FlowState, FlowTarget, Mark, Placed, collapsed, ink};
use crate::model::FlowModel;

pub fn list_key() -> Key {
    Key::of(("flow", "list"))
}

pub(crate) fn slide_key(group: Key) -> Key {
    group.child("slide")
}

pub struct Tinted {
    pub ink: Color,
    pub tint: Tint,
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, marks: &[Mark], within: Option<Key>, tinted: Option<&Tinted>, cx: &Ctx<'_>) {
    let m = &cx.tokens.motion;
    let phased = |e: Eased, ink: Color| match tinted.filter(|t| t.ink == ink) {
        Some(t) => Eased { enter: Some(e.to.from), ..e }.phased(Some(Phases { via: e.to.from, tint: t.tint, tint_first: true, first: m.layout, second: m.instant })),
        None => e,
    };
    let eased = |out: &mut Out<T>, eased: Option<Eased>, draw: &mut dyn FnMut(&mut Out<T>)| match eased {
        Some(e) => {
            out.eased(e);
            draw(out);
            out.b.select_slot(e.within);
        }
        None => draw(out),
    };
    let mut follow = None;
    for (n, m) in marks.iter().enumerate() {
        let k = key.child(n);
        let ease = within.filter(|_| follow.is_none());
        match m {
            Mark::Rect { rect, radius, ink } => eased(out, ease.map(|w| phased(Eased::rect(k.child("eased"), w, *rect), *ink)), &mut |out| out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius))),
            Mark::Band { x, edges, curvature, ink } => eased(out, ease.map(|w| phased(Eased::band(k.child("eased"), w, *edges), *ink)), &mut |out| out.b.band(k, *x, *edges, &BandStyle::solid(*ink).curvature(*curvature))),
            Mark::Stripes { x, edges, curvature } => eased(out, ease.map(|w| Eased::band(k.child("eased"), w, *edges)), &mut |out| out.b.band(k, *x, *edges, &BandStyle::hatch(widget_core::paint::stripes(cx, 0.0)).curvature(*curvature))),
            Mark::Line { ends, width, ink } => out.b.line(k, *ends, *width, *ink),
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Art { rect, art: a, radius } => art(out, k, *rect, a, *radius, cx),
            Mark::Follow(Some(at)) => {
                if let Some(w) = within {
                    out.eased(Eased::shift(k.child("eased"), w, *at));
                    follow = Some(w);
                }
            }
            Mark::Follow(None) => {
                if let Some(w) = follow.take() {
                    out.b.select_slot(w);
                }
            }
            Mark::Shown { .. } => {}
        }
    }
}

pub fn marks(model: &FlowModel, l: &FlowLayout, _state: &FlowState, cx: &Ctx<'_>, out: &mut Out<FlowTarget>) {
    if l.fixed.none.is_some() && (l.fixed.legend.is_none() || model.spec.0.hidden.is_empty()) {
        let said = Nothing { said: Some(&model.spec.0.none), pick: None, ranked: false };
        nothing("flow", model.hour, &said, l.body, cx, out);
        return;
    }
    if let Some((rect, entries, note, stamp)) = &l.fixed.legend {
        let key = Key::of(("flow", "legend"));
        let at = l.fixed.legend_at;
        out.group(key, *stamp, |out| legend_at(out, key.child("entries"), *rect, entries, note.as_deref(), at, cx));
        let places = legend_places(entries, *rect, note.as_deref(), at, cx);
        widget_core::legend_toggle::targets(out, Key::of(("flow", "legend-entry")), entries, &places, FlowTarget::Legend);
    }
    if l.fixed.none.is_some() {
        return;
    }
    if let Some((marks, stamp)) = &l.fixed.headers {
        let key = Key::of(("flow", "headers"));
        out.group(key, *stamp, |out| draw(out, key.child("marks"), marks, None, None, cx));
    }
    let view = Rect::new(l.body.x0, l.content_top, l.body.x1, l.content_top + l.viewport);
    let clip = out.b.clip(view);
    out.b.set_clip(clip);
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, view).clocked());
    out.members(l.present.iter().copied());
    for p in l.links.iter().chain(&l.nodes) {
        let slot = slide(out, p, l.offset(), cx);
        let lit = (!p.lit.is_empty()).then(|| p.group.child("lit"));
        if let Some(key) = lit {
            let _ = hover_slot(out, key, slot, cx);
        }
        out.group(p.group, p.stamp, |out| {
            let s = out.b.select_slot(slot);
            out.b.set_slot(s);
            if let Some(area) = p.area {
                out.area(p.target.clone(), area);
            }
            let tinted = p.enter.and_then(|e| e.tint).zip(ink(p)).map(|(tint, ink)| Tinted { ink, tint });
            out.owned(p.target.clone(), Reach::EXACT, |out| draw(out, p.group.child("marks"), &p.marks, Some(slot), tinted.as_ref(), cx));
            if let Some(ring) = p.ring {
                focus_ring(out, p.group.child("ring"), ring, cx);
            }
            let node = Node::new(p.group.child("node"), Role::ListItem, p.sem.rect).name(p.sem.name.clone()).value(p.sem.printed.clone(), p.sem.spoken.clone());
            out.b.node_in(node, list_key());
        });
        if let Some(key) = lit {
            out.b.select_slot(key);
            draw(out, key.child("marks"), &p.lit, None, None, cx);
        }
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}

fn slide<T: Hash + Clone>(out: &mut Out<T>, p: &Placed, offset: f32, cx: &Ctx<'_>) -> Key {
    let key = slide_key(p.group);
    let rect = p.sem.rect;
    let grown = Slide { offset: Point::new(0.0, offset), ..Slide::growing(key, p.enter.map_or(rect, |e| e.from), rect) };
    let enter = p.enter.and(grown.enter);
    let faded = cx.styles.breakdown.dim_opacity * if p.edge { cx.styles.flow.unfollowed_opacity } else { 1.0 };
    let opacity = if p.receded { faded } else { 1.0 };
    hover_paced(out, key, cx);
    out.slide(Slide { enter, leave: Some(Leave::into_rect(p.group, collapsed(rect, cx), rect)), opacity, ..grown });
    key
}
