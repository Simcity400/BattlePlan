use scene_marks::{AreaPaint, ClipId, Color, Key, Node, Rect, RectStyle, Role};
use widget_core::art::{ART_UNSHOWN, art, unshown};
use widget_core::ctx::Ctx;
use widget_core::out::{Moving, Out};
use widget_core::paint::{band, focus_ring, hatch};

use crate::draw::Mark;
use crate::layout::{CardLayout, CardState, CardTarget, flag_group, head_slot};
use crate::model::{CardModel, RowKind};

pub fn list_key() -> Key {
    Key::of(("card", "list"))
}

fn flag_node() -> Key {
    Key::of(("card", "flag node"))
}

fn flag_marks() -> Key {
    Key::of(("card", "flag marks"))
}

pub fn emit(out: &mut Out<CardTarget>, key: Key, marks: &[Mark], cx: &Ctx<'_>) {
    for (n, m) in marks.iter().enumerate() {
        let k = key.child(n);
        match m {
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Hatch { rect, radius } => out.b.hatch(k, *rect, &hatch(cx, *radius)),
            Mark::Fill { rect, radius, ink } => out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius)),
            Mark::Ring { rect, width, ink } => out.b.rect(k, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(f32::midpoint(rect.width(), 0.0)).stroke(*width, *ink)),
            Mark::Line { from, to, width, ink } => out.b.line(k, (*from, *to), *width, *ink),
            Mark::Art { rect, art: a, radius } => art(out, k, *rect, a, *radius, cx),
            Mark::Wedge { area, ink } => out.b.area(k, *area, &AreaPaint::Solid(*ink)),
            Mark::Meter(row) => widget_meter::row::draw(out, k, row, cx),
            Mark::Shown { .. } => {}
        }
    }
}

pub fn marks(model: &CardModel, l: &CardLayout, _state: &CardState, cx: &Ctx<'_>, out: &mut Out<CardTarget>) {
    let body = l.body;
    if model.rows.is_empty() && model.spec.0.heroes.is_empty() {
        let said = widget_core::states::Nothing { said: model.spec.0.empty.as_deref(), detail: None, ranked: false };
        widget_core::states::nothing("card", model.hour, &said, (&[], &[]), body, cx, out);
        return;
    }
    let clip = out.b.clip(body);
    out.b.set_clip(clip);
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, body).clocked());
    let offset = l.content_top();
    let head = &l.head;
    if head.height > 0.0 {
        let _ = out.moving(Moving { key: head_slot(), x: 0.0, y: l.head_top, offset, glide: false, axis: None, opacity: 1.0 });
        if let Some((rect, a)) = &head.flag {
            out.group(flag_group(), head.flag_stamp, |out| {
                emit(out, flag_marks(), &head.flag_marks, cx);
                let name = match unshown(a, cx) {
                    Some(short) => format!("{short} {ART_UNSHOWN}"),
                    None => a.short.to_string(),
                };
                out.b.node_in(Node::new(flag_node(), Role::Image, *rect).name(name), list_key());
            });
        }
        for h in &head.heroes {
            out.group(h.ids.group, h.stamp, |out| {
                if h.hovered && !h.focused {
                    band(out, h.ids.marks.child("hover"), h.rect, cx.styles.card.hover_band, cx);
                }
                if h.focused {
                    focus_ring(out, h.ids.marks.child("focus"), h.rect, cx);
                }
                emit(out, h.ids.marks, &h.drawn.marks, cx);
                out.area(CardTarget::Hero(h.key.clone()), h.rect);
                let s = &h.drawn.spoken;
                out.b.node_in(Node::new(h.ids.node, Role::ListItem, h.rect).name(s.name.clone()).value(s.printed.clone(), s.spoken.clone()), list_key());
            });
        }
    }
    let inset = cx.hairline();
    for p in &l.visible {
        let _ = out.moving(Moving { key: p.ids.slot, x: 0.0, y: p.top, offset, glide: true, axis: None, opacity: 1.0 });
        out.group(p.ids.group, p.stamp, |out| {
            let row = Rect::new(body.x0, 0.0, body.x1, p.height);
            if p.kind != RowKind::Section && p.hovered && !p.focused {
                let fill = if p.height > inset + inset { Rect::new(body.x0, inset, body.x1, p.height - inset) } else { row };
                band(out, p.ids.marks.child("hover"), fill, cx.styles.card.hover_band, cx);
            }
            if p.focused {
                focus_ring(out, p.ids.marks.child("focus"), row, cx);
            }
            emit(out, p.ids.marks, &p.marks, cx);
            let s = &p.spoken;
            let node = if p.kind == RowKind::Section {
                Node::new(p.ids.node, Role::Label, row).name(s.spoken.clone())
            } else {
                out.area(CardTarget::Row(p.key.clone()), row);
                Node::new(p.ids.node, Role::ListItem, row).name(s.name.clone()).value(s.printed.clone(), s.spoken.clone())
            };
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
