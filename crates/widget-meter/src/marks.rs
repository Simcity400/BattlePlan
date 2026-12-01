use scene_marks::{ClipId, Key, Node, Rect, Role};
use widget_core::ctx::Ctx;
use widget_core::out::{Moving, Out};
use widget_core::paint::focus_ring;

use crate::layout::{MeterLayout, MeterState, MeterTarget};
use crate::model::MeterModel;
use crate::row::draw;

pub fn list_key() -> Key {
    Key::of(("meter", "list"))
}

pub fn marks(model: &MeterModel, l: &MeterLayout, _state: &MeterState, cx: &Ctx<'_>, out: &mut Out<MeterTarget>) {
    let bottom = l.rows_top + l.viewport;
    let clip = out.b.clip(Rect::new(l.body.x0, l.rows_top, l.body.x1, bottom));
    out.b.set_clip(clip);
    out.node(Node::new(list_key(), Role::List, Rect::new(l.body.x0, l.rows_top, l.body.x1, bottom)).hour(model.hour));
    let offset = l.rows_top - l.scroll;
    for p in &l.visible {
        let slot = out.moving(Moving { key: p.ids.slot, x: 0.0, y: p.top, offset, glide: true, axis: None, opacity: 1.0 });
        out.b.set_slot(slot);
        out.group(p.ids.group, p.stamp, |out| {
            let band = Rect::new(l.body.x0, 0.0, l.body.x1, p.height);
            if p.focused {
                focus_ring(out, p.ids.marks.child("focus"), band, cx);
            }
            draw(out, p.ids.marks, &p.row, cx);
            let node = if p.heading {
                Node::new(p.ids.node, Role::Label, band).name(p.row.spoken.spoken.clone())
            } else {
                out.legacy_hit(MeterTarget::Row(p.key.clone()), band);
                Node::new(p.ids.node, Role::ListItem, band).name(p.row.spoken.name.clone()).value(p.row.spoken.printed.clone(), p.row.spoken.spoken.clone())
            };
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
