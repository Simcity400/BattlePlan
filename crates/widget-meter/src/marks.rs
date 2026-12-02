use scene_marks::{ClipId, Key, Node, Point, Rect, Role};
use widget_core::body::{Body, EmptyReason, StateText};
use widget_core::ctx::Ctx;
use widget_core::family::Skeleton;
use widget_core::out::{Moving, Out};
use widget_core::paint::{band, focus_ring};

use crate::layout::{MeterLayout, MeterState, MeterTarget};
use crate::model::{Height, MeterModel};
use crate::row::draw;

const METER_EMPTY: &str = "Nothing to show at this date.";

pub fn list_key() -> Key {
    Key::of(("meter", "list"))
}

pub fn marks(model: &MeterModel, l: &MeterLayout, _state: &MeterState, cx: &Ctx<'_>, out: &mut Out<MeterTarget>) {
    if l.visible.is_empty() {
        out.clock(model.hour);
        let message = METER_EMPTY.to_owned();
        let body = Body::Empty { reason: EmptyReason::Nothing { message: Some(message.clone()), partial: false } };
        let text = StateText { title: Some(message), ..StateText::default() };
        widget_core::states::marks(&body, &text, Skeleton::Rows, l.body, cx, out);
        return;
    }
    let st = &cx.styles.meter;
    let bottom = l.rows_top + l.viewport;
    let clip = out.b.clip(Rect::new(l.body.x0, l.rows_top, l.body.x1, bottom));
    out.b.set_clip(clip);
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, Rect::new(l.body.x0, l.rows_top, l.body.x1, bottom)).clocked());
    let offset = l.rows_top - l.scroll;
    let inset = cx.hairline();
    let x0 = (l.body.x0 + st.pad_x).min(l.body.x1);
    let x1 = (l.body.x1 - st.pad_x).max(x0);
    let divide = model.spec.0.height != Height::Compact;
    for p in &l.visible {
        let slot = out.moving(Moving { key: p.ids.slot, x: 0.0, y: p.top, offset, glide: true, axis: None, opacity: 1.0 });
        out.b.set_slot(slot);
        out.group(p.ids.group, p.stamp, |out| {
            let row = Rect::new(l.body.x0, 0.0, l.body.x1, p.height);
            if !p.heading && p.hovered && !p.focused {
                let fill = if p.height > inset + inset { Rect::new(l.body.x0, inset, l.body.x1, p.height - inset) } else { row };
                band(out, p.ids.marks.child("hover"), fill, st.hover_band, cx);
            }
            if p.focused {
                focus_ring(out, p.ids.marks.child("focus"), row, cx);
            }
            draw(out, p.ids.marks, &p.row, cx);
            if !p.heading && divide && x1 > x0 {
                let y = p.height - f32::midpoint(inset, 0.0);
                out.b.line(p.ids.marks.child("divider"), (Point::new(x0, y), Point::new(x1, y)), inset, cx.ink(st.row_divider));
            }
            let node = if p.heading {
                Node::new(p.ids.node, Role::Label, row).name(p.row.spoken.spoken.clone())
            } else {
                out.area(MeterTarget::Row(p.key.clone()), row);
                Node::new(p.ids.node, Role::ListItem, row).name(p.row.spoken.name.clone()).value(p.row.spoken.printed.clone(), p.row.spoken.spoken.clone())
            };
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
