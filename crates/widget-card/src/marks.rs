use scene_marks::{AreaPaint, ClipId, Color, Key, Node, Rect, RectStyle, Role};
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Eased, Moving, Out, Slide};
use widget_core::paint::{focus_ring, hover_band};

use crate::draw::Mark;
use crate::layout::{CardLayout, CardState, CardTarget, Ids, flag_group, head_slot, profile_group};
use crate::model::{CardModel, RowKind};

pub const OPEN: &str = "Open";
pub(crate) const FOLDED: &str = "Folded";

pub fn list_key() -> Key {
    Key::of(("card", "list"))
}

fn flag_node() -> Key {
    Key::of(("card", "flag node"))
}

fn flag_marks() -> Key {
    Key::of(("card", "flag marks"))
}

fn profile_node() -> Key {
    Key::of(("card", "profile node"))
}

fn profile_marks() -> Key {
    Key::of(("card", "profile marks"))
}

pub fn emit(out: &mut Out<CardTarget>, key: Key, marks: &[Mark], within: Key, cx: &Ctx<'_>) {
    for (n, m) in marks.iter().enumerate() {
        let k = key.child(n);
        match m {
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Fill { rect, radius, ink } => out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius)),
            Mark::Ring { rect, width, ink } => out.b.rect(k, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(f32::midpoint(rect.width(), 0.0)).stroke(*width, *ink)),
            Mark::Line { from, to, width, ink } => out.b.line(k, (*from, *to), *width, *ink),
            Mark::Art { rect, art: a, radius } => art(out, k, *rect, a, *radius, cx),
            Mark::Emblem { rect, art: a } => widget_core::art::emblem(out, k, *rect, a, cx),
            Mark::Icon { rect, icon, ink } => widget_core::icons::draw(out, k, *rect, *icon, *ink),
            Mark::Wedge { area, ink } => out.b.area(k, *area, &AreaPaint::Solid(*ink)),
            Mark::Flip(Some((about, vertical))) => {
                out.eased(Eased::flip(key.child("flip"), within, *about, *vertical));
            }
            Mark::Flip(None) => {
                out.b.select_slot(within);
            }
            Mark::Meter(row) => crate::meter::row::draw(out, k, row, Some(within), cx),
            Mark::Shown { .. } => {}
        }
    }
}

pub(crate) fn says_nothing(model: &CardModel, l: &CardLayout) -> bool {
    model.rows.is_empty() && model.spec.0.heroes.is_empty() && l.head.profile.is_none()
}

pub fn marks(model: &CardModel, l: &CardLayout, _state: &CardState, cx: &Ctx<'_>, out: &mut Out<CardTarget>) {
    let body = l.body;
    if says_nothing(model, l) {
        let said = widget_core::states::Nothing::of(model.spec.0.empty.as_ref(), false);
        widget_core::states::nothing("card", model.hour, &said, body, cx, out);
        return;
    }
    let clip = out.b.clip(Rect::new(body.x0, body.y0, body.x1, body.y0 + l.window));
    out.b.set_clip(clip);
    out.clock(model.hour);
    let st = &cx.styles.card;
    out.glide(cx.tokens.motion.get(if l.folding { st.fold_motion } else { st.slide_motion }).seconds());
    out.node(Node::new(list_key(), Role::List, body).clocked());
    let offset = l.content_top();
    let head = &l.head;
    if head.height > 0.0 {
        let _ = out.moving(Moving { key: head_slot(), x: 0.0, y: l.head_top, offset, glide: false, axis: None, opacity: 1.0 });
        if let Some((rect, a)) = &head.flag {
            out.group(flag_group(), head.flag_stamp, |out| {
                emit(out, flag_marks(), &head.flag_marks, head_slot(), cx);
                out.b.node_in(Node::new(flag_node(), Role::Image, *rect).name(a.short.to_string()), list_key());
            });
        }
        if let Some((rect, drawn)) = &head.profile {
            out.group(profile_group(), head.profile_stamp, |out| {
                emit(out, profile_marks(), &drawn.marks, head_slot(), cx);
                let s = &drawn.spoken;
                out.b.node_in(Node::new(profile_node(), Role::Label, *rect).name(s.spoken.clone()), list_key());
            });
        }
        for h in &head.heroes {
            let target = CardTarget::Hero(h.key.clone());
            if h.hovered && !h.focused && crate::tooltip(model, l, &target).is_some_and(|tip| tip.adds()) {
                let slot = out.b.select_slot(head_slot());
                hover_band(out, h.ids.marks.child("lit"), (head_slot(), slot), h.rect, cx.styles.card.hover_band, cx);
                out.b.select_slot(head_slot());
            }
            out.group(h.ids.group, h.stamp, |out| {
                if h.focused {
                    focus_ring(out, h.ids.marks.child("focus"), h.rect, cx);
                }
                emit(out, h.ids.marks, &h.drawn.marks, head_slot(), cx);
                out.area(target, h.rect);
                let s = &h.drawn.spoken;
                out.b.node_in(Node::new(h.ids.node, Role::ListItem, h.rect).name(s.name.clone()).value(s.printed.clone(), s.spoken.clone()), list_key());
            });
        }
        if let Some((track, share)) = head.playback {
            let split = (track.x0 + track.width() * share).round().clamp(track.x0, track.x1);
            let radius = f32::midpoint(track.height(), 0.0);
            if split < track.x1 {
                out.b.rect(head_slot().child("paused"), Rect::new(split, track.y0, track.x1, track.y1), &RectStyle::fill(cx.ink(st.label_ink)).radius(radius));
            }
            if split > track.x0 {
                out.b.rect(head_slot().child("playing"), Rect::new(track.x0, track.y0, split, track.y1), &RectStyle::fill(cx.ink(st.running_mark)).radius(radius));
            }
        }
    }
    let inset = cx.hairline();
    out.members(model.rows.rows().iter().map(|r| Ids::row(&r.key).slot));
    for p in &l.visible {
        let slot = out.slide(Slide::row(p.ids.slot, p.slot.top, offset));
        let row = Rect::new(p.slot.x0, 0.0, p.slot.x1, p.slot.height);
        if p.hovered && !p.focused {
            let fill = if p.slot.height > inset + inset { Rect::new(row.x0, inset, row.x1, p.slot.height - inset) } else { row };
            hover_band(out, p.ids.marks.child("lit"), (p.ids.slot, slot), fill, cx.styles.card.hover_band, cx);
        }
        out.group(p.ids.group, p.stamp, |out| {
            if p.focused {
                focus_ring(out, p.ids.marks.child("focus"), row, cx);
            }
            if p.index == 0 && let Some(placeholder) = &model.spec.0.lead_placeholder {
                for mark in &p.marks {
                    let Mark::Art { rect, art: picture, radius } = mark else { continue };
                    if picture.is_flag() || picture.handle == placeholder.handle {
                        continue;
                    }
                    let size = widget_core::art::pixels(*rect);
                    if cx.art.sprite(&placeholder.handle, size).is_none() {
                        out.want_art(&placeholder.handle, size);
                    } else if cx.art.sprite(&picture.handle, size).is_none() && cx.art.shown(&placeholder.handle) {
                        art(out, p.ids.marks.child("placeholder"), *rect, placeholder, *radius, cx);
                    }
                    break;
                }
            }
            emit(out, p.ids.marks, &p.marks, p.ids.slot, cx);
            let s = &p.spoken;
            out.area(CardTarget::Row(p.key.clone()), row);
            let node = if p.kind == RowKind::Section {
                Node::new(p.ids.node, Role::Button, row).name(s.spoken.clone()).value(String::new(), if p.folded { FOLDED } else { OPEN })
            } else {
                Node::new(p.ids.node, Role::ListItem, row).name(s.name.clone()).value(s.printed.clone(), s.spoken.clone())
            };
            out.b.node_in(node, list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    widget_core::frame::row_rail(Key::of(("card", "rail")), body, l.scroll, &l.rows(model), cx, out);
}
