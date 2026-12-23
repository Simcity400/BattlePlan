use std::hash::Hash;

use scene_marks::{ClipId, Color, Key, Node, Reach, Rect, RectStyle, Role};
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Eased, Moving, Out, Ranked, Slide};
use widget_core::paint::hatch;

use crate::breakdown::layout::{self, BreakdownLayout, BreakdownState, Mark};
use crate::breakdown::level::{Piece, Step};
use crate::breakdown::model::BreakdownModel;

pub fn list_key() -> Key {
    Key::of(("breakdown", "list"))
}

fn emit<T: Hash + Clone>(m: &Mark, within: Key, cx: &Ctx<'_>, out: &mut Out<T>) {
    match m {
        Mark::Fill { key, rect, colour, radius, corners } => {
            out.eased(Eased::rect(key.child("eased"), within, (*rect).into()));
            out.b.rect(*key, *rect, &RectStyle::fill(*colour).radius(*radius).corners(*corners));
            out.b.select_slot(within);
        }
        Mark::Hatch { key, rect, radius } => {
            out.eased(Eased::rect(key.child("eased"), within, (*rect).into()));
            out.b.hatch(*key, *rect, &hatch(cx, *radius));
            out.b.select_slot(within);
        }
        Mark::Sector { key, centre, radii, angles, gap, colour } => {
            let mut sector = Eased::sector(key.child("eased"), within, *radii, (*angles).into());
            let inset = cx.styles.breakdown.ring_lift.min(f32::midpoint(radii.1 - radii.0, 0.0));
            sector.enter = Some([radii.0 + inset, radii.1 - inset, angles.0, angles.1]);
            sector.shade = (f32::from(colour.a()) / f32::from(u8::MAX)).into();
            out.eased(sector);
            out.b.sector(*key, *centre, *radii, *angles, *gap, *colour);
            out.b.select_slot(within);
        }
        Mark::SectorHit { key, centre, radii, angles, gap } => {
            out.b.sector(*key, *centre, *radii, *angles, *gap, Color::TRANSPARENT);
        }
        Mark::Band { key, rect, colour, radius } => out.b.rect(*key, *rect, &RectStyle::fill(*colour).radius(*radius)),
        Mark::Text { key, origin, text, ink } => out.b.text(*key, *origin, text, *ink),
        Mark::Line { key, from, to, width, colour } => out.b.line(*key, (*from, *to), *width, *colour),
        Mark::Art { key, rect, art: a, radius } => {
            if a.is_flag() || !widget_core::art::trimmed_icon(out, *key, *rect, a, 1.0, cx) {
                art(out, *key, *rect, a, *radius, cx);
            }
        }
        Mark::Said { key, rect, name, value, .. } => {
            out.b.node_in(Node::new(*key, Role::ListItem, *rect).name(name.clone()).value(value.clone(), value.clone()), list_key());
        }
        Mark::Outline { key, rect, colour, radius } => out.b.rect(*key, *rect, &widget_core::paint::outline_in(cx, *colour, *radius)),
        Mark::Toggle { key, rect, name, id, hidden } => {
            out.node(widget_core::legend_toggle::node(*key, *rect, name, id, *hidden));
        }
        Mark::Shown { .. } | Mark::Own(_) | Mark::Area { .. } => {}
    }
}

fn draw<T: Hash + Clone>(marks: &[Mark], within: Key, cx: &Ctx<'_>, out: &mut Out<T>, wrap: &impl Fn(Piece) -> T) {
    let mut owner: Option<&Piece> = None;
    for m in marks {
        match m {
            Mark::Own(piece) => owner = piece.as_ref(),
            Mark::Area { piece, rect } => {
                out.area(wrap(piece.clone()), *rect);
            }
            Mark::Said { .. } | Mark::Shown { .. } | Mark::Band { .. } | Mark::Toggle { .. } => emit(m, within, cx, out),
            drawn => match owner {
                Some(piece) => {
                    out.owned(wrap(piece.clone()), Reach::EXACT, |out| emit(drawn, within, cx, out));
                }
                None => emit(drawn, within, cx, out),
            },
        }
    }
}

pub fn marks(model: &BreakdownModel, l: &BreakdownLayout, state: &BreakdownState, cx: &Ctx<'_>, out: &mut Out<Piece>) {
    marks_into(model, l, state, cx, out, &|p| p, None);
}

pub fn bar_rect(l: &BreakdownLayout) -> Option<Rect> {
    let track = Key::of(("breakdown", "track"));
    l.picture.iter().find_map(|m| match m {
        Mark::Fill { key, rect, .. } if *key == track => Some(*rect),
        _ => None,
    })
}

pub(crate) fn marks_into<T: Hash + Clone>(model: &BreakdownModel, l: &BreakdownLayout, state: &BreakdownState, cx: &Ctx<'_>, out: &mut Out<T>, wrap: &impl Fn(Piece) -> T, grow: Option<Rect>) {
    if let Some(text) = &l.missing_root {
        let said = widget_core::states::Nothing { said: Some(text), pick: None, ranked: false };
        widget_core::states::nothing("breakdown", model.hour, &said, l.body, cx, out);
        return;
    }
    if layout::says_nothing(model) {
        let said = widget_core::states::Nothing::of(model.spec.0.empty.as_ref(), false);
        widget_core::states::nothing("breakdown", model.hour, &said, l.body, cx, out);
        return;
    }
    if let Some((rect, name)) = &l.context {
        out.node(Node::new(Key::of(("breakdown", "context")), Role::Label, *rect).name(name.clone()));
    }
    out.clock(model.hour);
    let order: Vec<_> = l.picture.iter().filter_map(|mark| match mark {
        Mark::Sector { key, .. } | Mark::Fill { key, .. } | Mark::Hatch { key, .. } => Some(*key),
        _ => None,
    }).collect();
    out.partition(Key::of(order));
    let picture = Key::of(("breakdown", "picture slot"));
    if l.dial.is_some() {
        let source = state.path.last().map(|step| {
            let piece = match step {
                Step::Row(key) => Piece::Row(key.clone()),
                Step::Other { parent, from } => Piece::Other { parent: parent.clone(), from: *from },
            };
            ["arc", "outer"].map(|kind| layout::key(kind, &piece).child("eased"))
        });
        out.ring_level(Key::of(&state.path), source, picture);
    }
    out.node(Node::new(list_key(), Role::List, l.body).name(l.drilled.as_ref().map_or_else(|| model.spec.0.title.to_string(), |d| d.title.clone())).clocked());
    match grow.zip(bar_rect(l)) {
        Some((from, bar)) => {
            out.slide(Slide::growing(picture, from, bar));
        }
        None => {
            out.moving(Moving { key: picture, x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
        }
    }
    out.group(Key::of(("breakdown", "picture")), l.picture_stamp, |out| draw(&l.picture, picture, cx, out, wrap));
    let Some(list) = &l.list else { return };
    let clip = out.b.clip(Rect::new(list.rect.x0, list.rect.y0, list.rect.x1, list.rect.y0 + list.whole));
    out.b.set_clip(clip);
    let offset = list.rect.y0 - list.scroll;
    let below = (list.extent <= list.rect.height()).then_some(list.rect.height());
    let mut slots = Vec::with_capacity(list.rows.len());
    for row in &list.rows {
        let slot = out.moving(Moving { key: row.slot, x: 0.0, y: row.top, offset, glide: true, axis: None, opacity: 1.0 });
        slots.push(slot);
    }
    let paint = out.layered(list.rows.iter().map(|r| (r.slot, r.top)));
    for i in paint {
        let row = &list.rows[i];
        let _ = out.ranked(Ranked { row: row.slot, with: (None, None), place: row.place, enter: below, leave: below, up: row.slot.child("up"), down: row.slot.child("down"), tie: None });
        out.b.set_slot(slots[i]);
        if let Some(rect) = row.lit {
            widget_core::paint::hover_band(out, row.slot.child("lit"), (row.slot, slots[i]), rect, cx.styles.breakdown.hover_band, cx);
        }
        out.group(row.group, row.stamp, |out| draw(&row.marks, row.slot, cx, out, wrap));
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
    widget_core::frame::row_rail(Key::of(("breakdown", "rail")), list.rect, list.scroll, &l.rows(), cx, out);
    let _ = Color::TRANSPARENT;
}
