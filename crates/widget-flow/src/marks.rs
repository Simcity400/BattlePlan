use std::hash::Hash;

use scene_marks::{BandStyle, ClipId, Key, Node, Reach, Rect, RectStyle, Role};
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Eased, Moving, Out};
use widget_core::paint::{focus_ring, legend, lift_plate_in};
use widget_core::states::{Nothing, nothing};

use crate::layout::{FlowLayout, FlowState, FlowTarget, Mark};
use crate::model::FlowModel;

pub fn list_key() -> Key {
    Key::of(("flow", "list"))
}

pub fn content_key() -> Key {
    Key::of(("flow", "content"))
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, marks: &[Mark], within: Option<Key>, cx: &Ctx<'_>) {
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
            Mark::Rect { rect, radius, ink } => eased(out, ease.map(|w| Eased::rect(k.child("eased"), w, *rect)), &mut |out| out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius))),
            Mark::Band { x, edges, curvature, ink } => eased(out, ease.map(|w| Eased::band(k.child("eased"), w, *edges)), &mut |out| out.b.band(k, *x, *edges, &BandStyle::solid(*ink).curvature(*curvature))),
            Mark::Line { ends, width, ink } => out.b.line(k, *ends, *width, *ink),
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Art { rect, art: a, radius } => art(out, k, *rect, a, *radius, cx),
            Mark::Plate { rect } => lift_plate_in(out, k, *rect, cx),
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
    if l.fixed.none.is_some() {
        let said = Nothing { said: Some(&model.spec.0.none), ranked: false };
        nothing("flow", model.hour, &said, l.body, cx, out);
        return;
    }
    if let Some((rect, entries, note, stamp)) = &l.fixed.legend {
        let key = Key::of(("flow", "legend"));
        out.group(key, *stamp, |out| legend(out, key.child("entries"), *rect, entries, note.as_deref(), cx));
        for (n, (id, hit)) in l.fixed.toggles.iter().enumerate() {
            let target = FlowTarget::Legend(id.clone());
            out.area(target, *hit);
            let label = entries.iter().zip(&l.fixed.toggles).nth(n).map_or("", |(e, _)| e.label.as_str());
            out.node(widget_core::legend_toggle::node(key.child(("toggle", n)), *hit, label, widget_core::legend_toggle::is_hidden(&model.spec.0.hidden, id)));
        }
    }
    if let Some((marks, stamp)) = &l.fixed.headers {
        let key = Key::of(("flow", "headers"));
        out.group(key, *stamp, |out| draw(out, key.child("marks"), marks, None, cx));
    }
    let view = Rect::new(l.body.x0, l.content_top, l.body.x1, l.content_top + l.viewport);
    let clip = out.b.clip(view);
    out.b.set_clip(clip);
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, view).clocked());
    out.moving(Moving { key: content_key(), x: 0.0, y: 0.0, offset: l.offset(), glide: false, axis: None, opacity: 1.0 });
    for p in l.links.iter().chain(&l.nodes) {
        out.group(p.group, p.stamp, |out| {
            if let Some(area) = p.area {
                out.area(p.target.clone(), area);
            }
            out.owned(p.target.clone(), Reach::EXACT, |out| draw(out, p.group.child("marks"), &p.marks, Some(content_key()), cx));
            if let Some(ring) = p.ring {
                focus_ring(out, p.group.child("ring"), ring, cx);
            }
            let node = Node::new(p.group.child("node"), Role::ListItem, p.sem.rect).name(p.sem.name.clone()).value(p.sem.printed.clone(), p.sem.spoken.clone());
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
