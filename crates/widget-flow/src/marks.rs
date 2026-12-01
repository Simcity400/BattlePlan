use std::hash::Hash;

use scene_marks::{BandStyle, ClipId, Key, Node, Rect, RectStyle, Role};
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Moving, Out};
use widget_core::paint::{focus_ring, hatch, legend};

use crate::layout::{FlowLayout, FlowState, FlowTarget, Mark};
use crate::model::FlowModel;
use crate::ribbon::Hit;

pub fn list_key() -> Key {
    Key::of(("flow", "list"))
}

pub fn content_key() -> Key {
    Key::of(("flow", "content"))
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, marks: &[Mark], cx: &Ctx<'_>) {
    for (n, m) in marks.iter().enumerate() {
        let k = key.child(n);
        match m {
            Mark::Rect { rect, radius, ink } => out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius)),
            Mark::Hatch { rect } => out.b.hatch(k, *rect, &hatch(cx, 0.0)),
            Mark::Band { x, edges, curvature, ink } => out.b.band(k, *x, *edges, &BandStyle::solid(*ink).curvature(*curvature)),
            Mark::BandHatch { x, edges, curvature } => out.b.band(k, *x, *edges, &BandStyle::hatch(hatch(cx, 0.0)).curvature(*curvature)),
            Mark::Line { ends, width, ink } => out.b.line(k, *ends, *width, *ink),
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Art { rect, art: a, radius } => art(out, k, *rect, a, *radius, cx),
            Mark::Ring { rect } => focus_ring(out, k, *rect, cx),
            Mark::Shown { .. } => {}
        }
    }
}

pub fn marks(model: &FlowModel, l: &FlowLayout, _state: &FlowState, cx: &Ctx<'_>, out: &mut Out<FlowTarget>) {
    if let Some((rect, entries, note, stamp)) = &l.fixed.legend {
        let key = Key::of(("flow", "legend"));
        out.group(key, *stamp, |out| legend(out, key.child("entries"), *rect, entries, note.as_deref(), cx));
    }
    if let Some((marks, stamp)) = &l.fixed.headers {
        let key = Key::of(("flow", "headers"));
        out.group(key, *stamp, |out| draw(out, key.child("marks"), marks, cx));
    }
    if let Some((marks, stamp)) = &l.fixed.none {
        let key = Key::of(("flow", "none"));
        out.group(key, *stamp, |out| draw(out, key.child("marks"), marks, cx));
    }
    let view = Rect::new(l.body.x0, l.content_top, l.body.x1, l.content_top + l.viewport);
    let clip = out.b.clip(view);
    out.b.set_clip(clip);
    out.node(Node::new(list_key(), Role::List, view).hour(model.hour));
    out.moving(Moving { key: content_key(), x: 0.0, y: 0.0, offset: l.offset(), glide: false, axis: None, opacity: 1.0 });
    for p in l.links.iter().chain(&l.nodes) {
        out.group(p.group, p.stamp, |out| {
            draw(out, p.group.child("marks"), &p.marks, cx);
            for h in &p.hits {
                match h {
                    Hit::Rect(r) => {
                        out.legacy_hit(p.target.clone(), *r);
                    }
                    Hit::Band { x, edges, curvature } => {
                        let key = out.legacy_hit(p.target.clone(), Rect::default());
                        out.b.legacy_hit_band(key, *x, *edges, *curvature);
                    }
                }
            }
            let node = Node::new(p.group.child("node"), Role::ListItem, p.sem.rect).name(p.sem.name.clone()).value(p.sem.printed.clone(), p.sem.spoken.clone());
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
