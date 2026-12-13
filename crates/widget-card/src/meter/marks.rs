use scene_marks::{ClipId, Key, Node, Point, Rect, Role};
use widget_core::ctx::Ctx;
use widget_core::out::{Exit, Leave, Out, Slide, UNSCALED};
use widget_core::paint::{band, focus_ring};
use widget_core::states::{Nothing, nothing};

use crate::meter::layout::{Ids, MeterLayout, MeterState, MeterTarget};
use crate::meter::model::{Height, MeterModel};
use crate::meter::row::draw;

pub const OPEN: &str = "Open";
pub const FOLDED: &str = "Folded";

pub fn list_key() -> Key {
    Key::of(("meter", "list"))
}

pub fn marks(model: &MeterModel, l: &MeterLayout, _state: &MeterState, cx: &Ctx<'_>, out: &mut Out<MeterTarget>) {
    if l.visible.is_empty() {
        nothing("meter", model.hour, &Nothing::of(model.spec.0.empty.as_ref(), false), l.body, cx, out);
        return;
    }
    let st = &cx.styles.meter;
    let bottom = l.rows_top + l.window;
    let clip = out.b.clip(Rect::new(l.lane.x0, l.rows_top, l.lane.x1, bottom.ceil()));
    out.b.set_clip(clip);
    out.clock(model.hour);
    if l.folding {
        out.glide(cx.tokens.motion.get(st.fold_motion).seconds());
    }
    out.node(Node::new(list_key(), Role::List, Rect::new(l.lane.x0, l.rows_top, l.lane.x1, bottom)).clocked());
    let offset = l.rows_top - l.scroll;
    let inset = cx.hairline();
    let x0 = (l.lane.x0 + st.pad_x).min(l.lane.x1);
    let x1 = (l.lane.x1 - st.pad_x).max(x0);
    let divide = model.spec.0.height != Height::Compact;
    out.members(model.rows.rows().iter().map(|r| Ids::of(&r.key).slot));
    for p in &l.visible {
        let enter = l.arrived.contains(&p.ids.slot).then(|| (Point::new(0.0, p.top - p.height), UNSCALED));
        let leave = Some(Leave { x: None, y: Some(Exit { member: p.ids.slot, to: l.extent, along: None }), fit: None });
        let slot = out.slide(Slide { key: p.ids.slot, at: Point::new(0.0, p.top), offset: Point::new(0.0, offset), enter, leave, opacity: 1.0 });
        out.b.set_slot(slot);
        out.group(p.ids.group, p.stamp, |out| {
            let row = p.target(l.lane);
            if !p.heading && p.hovered && !p.focused {
                let fill = if p.height > inset + inset { Rect::new(row.x0, inset, row.x1, p.height - inset) } else { row };
                band(out, p.ids.marks.child("hover"), fill, st.hover_band, cx);
            }
            if p.focused {
                focus_ring(out, p.ids.marks.child("focus"), row, cx);
            }
            draw(out, p.ids.marks, &p.row, Some(p.ids.slot), cx);
            if p.folded.is_none() && divide && x1 > x0 && p.chip.is_none_or(|c| c.last) {
                let y = p.height - f32::midpoint(inset, 0.0);
                out.b.line(p.ids.marks.child("divider"), (Point::new(x0, y), Point::new(x1, y)), inset, cx.ink(st.row_divider));
            }
            if !p.heading || p.folded.is_some() || p.row.shortened() {
                out.area(MeterTarget::Row(p.key.clone()), row);
            }
            let node = if let Some(folded) = p.folded {
                Node::new(p.ids.node, Role::Button, row).name(p.row.spoken.spoken.clone()).value(String::new(), if folded { FOLDED } else { OPEN })
            } else if p.heading {
                Node::new(p.ids.node, Role::Label, row).name(p.row.spoken.spoken.clone())
            } else {
                Node::new(p.ids.node, Role::ListItem, row).name(p.row.spoken.name.clone()).value(p.row.spoken.printed.clone(), p.row.spoken.spoken.clone())
            };
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    widget_core::frame::row_rail(Key::of(("meter", "rail")), l.body.with_y(l.rows_top, l.rows_top + l.viewport), l.scroll, &l.rows(model), cx, out);
}
