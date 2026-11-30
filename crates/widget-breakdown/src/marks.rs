use scene_marks::{ClipId, Color, Key, Node, Rect, RectStyle, Role, Tween};
use scene_style::RadiusRole;
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Moving, Out};
use widget_core::paint::{focus_ring, hatch};

use crate::layout::{BreakdownLayout, BreakdownState, Mark, Piece};
use crate::model::BreakdownModel;

pub fn list_key() -> Key {
    Key::of(("breakdown", "list"))
}

fn emit(m: &Mark, cx: &Ctx<'_>, out: &mut Out<Piece>) {
    match m {
        Mark::Band { key, rect, colour } => out.b.rect(*key, *rect, &RectStyle::fill(*colour).radius(cx.radius(RadiusRole::Control))),
        Mark::Focus { key, rect } => focus_ring(out, *key, *rect, cx),
        Mark::Fill { key, rect, colour, radius, corners } => out.b.rect(*key, *rect, &RectStyle::fill(*colour).radius(*radius).corners(*corners)),
        Mark::Outline { key, rect, colour, width, radius } => out.b.rect(*key, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(*radius).stroke(*width, *colour)),
        Mark::Hatch { key, rect, radius } => out.b.hatch(*key, *rect, &hatch(cx, *radius)),
        Mark::Sector { key, centre, radii, angles, gap, colour } => out.b.sector(*key, *centre, *radii, *angles, *gap, *colour),
        Mark::Text { key, origin, text, ink } => out.b.text(*key, *origin, text, *ink),
        Mark::Line { key, from, to, width, colour } => out.b.line(*key, (*from, *to), *width, *colour),
        Mark::Art { key, rect, art: a } => art(out, *key, *rect, a, cx.styles.breakdown.flag_radius, cx),
        Mark::Shown { .. } => {}
    }
}

fn node_key(piece: &Piece) -> Key {
    Key::of(("breakdown", "node", format!("{piece:?}").as_str()))
}

pub fn marks(model: &BreakdownModel, l: &BreakdownLayout, _state: &BreakdownState, cx: &Ctx<'_>, out: &mut Out<Piece>) {
    out.node(Node::new(list_key(), Role::List, l.body).name(model.spec.0.label.to_string()).hour(model.hour));
    out.group(Key::of(("breakdown", "picture")), l.picture_stamp, |out| {
        for m in &l.picture {
            emit(m, cx, out);
        }
        for (piece, rect) in &l.picture_hits {
            out.hit(piece.clone(), *rect);
        }
        if let Some(ring) = &l.ring {
            for s in &ring.slices {
                let radii = if s.outer { ring.outer } else { ring.inner };
                out.hit_sector(s.piece.clone(), ring.centre, radii, Tween::new((s.a0, s.a1), s.then));
            }
        }
        for e in &l.entries {
            if let Some((rect, spoken)) = &e.node {
                let role = if e.piece == Piece::Whole { Role::Label } else { Role::ListItem };
                out.b.node_in(Node::new(node_key(&e.piece), role, *rect).name(spoken.name.clone()).value(spoken.printed.clone(), spoken.spoken.clone()), list_key());
            }
        }
    });
    let Some(list) = &l.list else { return };
    let clip = out.b.clip(list.rect);
    out.b.set_clip(clip);
    let offset = list.rect.y0 - list.scroll;
    for row in &list.rows {
        out.moving(Moving { key: row.slot, x: 0.0, y: row.top, offset, glide: false, axis: None, opacity: 1.0 });
        out.group(row.group, row.stamp, |out| {
            for m in &row.marks {
                emit(m, cx, out);
            }
            for (piece, rect) in &row.hits {
                out.hit(piece.clone(), *rect);
            }
            let bounds = Rect::new(list.rect.x0, 0.0, list.rect.x1, row.height);
            out.b.node_in(Node::new(node_key(&row.piece), Role::ListItem, bounds).name(row.spoken.name.clone()).value(row.spoken.printed.clone(), row.spoken.spoken.clone()), list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
