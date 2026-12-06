use scene_marks::{ClipId, Color, Key, Node, Reach, Rect, RectStyle, Role};
use scene_style::RadiusRole;
use widget_core::art::art;
use widget_core::ctx::Ctx;
use widget_core::out::{Eased, Moving, Out};
use widget_core::paint::focus_ring;

use crate::layout::{BreakdownLayout, BreakdownState, Mark, Piece};
use crate::model::BreakdownModel;

pub fn list_key() -> Key {
    Key::of(("breakdown", "list"))
}

fn emit(m: &Mark, within: Key, cx: &Ctx<'_>, out: &mut Out<Piece>) {
    match m {
        Mark::Band { key, rect, colour } => out.b.rect(*key, *rect, &RectStyle::fill(*colour).radius(cx.radius(RadiusRole::Control))),
        Mark::Focus { key, rect } => focus_ring(out, *key, *rect, cx),
        Mark::Fill { key, rect, colour, radius, corners } => {
            out.eased(Eased::rect(key.child("eased"), within, *rect));
            out.b.rect(*key, *rect, &RectStyle::fill(*colour).radius(*radius).corners(*corners));
            out.b.select_slot(within);
        }
        Mark::Outline { key, rect, colour, width, radius } => out.b.rect(*key, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(*radius).stroke(*width, *colour)),
        Mark::Sector { key, centre, radii, angles, gap, colour } => {
            out.eased(Eased::sector(key.child("eased"), within, *radii, *angles));
            out.b.sector(*key, *centre, *radii, *angles, *gap, *colour);
            out.b.select_slot(within);
        }
        Mark::Text { key, origin, text, ink } => out.b.text(*key, *origin, text, *ink),
        Mark::Line { key, from, to, width, colour } => out.b.line(*key, (*from, *to), *width, *colour),
        Mark::Art { key, rect, art: a } => art(out, *key, *rect, a, cx.styles.breakdown.flag_radius, cx),
        Mark::Shown { .. } | Mark::Own(_) | Mark::Area { .. } => {}
    }
}

fn draw(marks: &[Mark], within: Key, cx: &Ctx<'_>, out: &mut Out<Piece>) {
    let mut owner: Option<&Piece> = None;
    for m in marks {
        match m {
            Mark::Own(piece) => owner = piece.as_ref(),
            Mark::Area { piece, rect } => {
                out.area(piece.clone(), *rect);
            }
            Mark::Focus { .. } | Mark::Outline { .. } | Mark::Shown { .. } => emit(m, within, cx, out),
            drawn => match owner {
                Some(piece) => {
                    out.owned(piece.clone(), Reach::EXACT, |out| emit(drawn, within, cx, out));
                }
                None => emit(drawn, within, cx, out),
            },
        }
    }
}

fn node_key(piece: &Piece) -> Key {
    Key::of(("breakdown", "node", format!("{piece:?}").as_str()))
}

pub(crate) fn says_nothing(model: &BreakdownModel) -> bool {
    let zero = model.spec.0.whole.measured().is_some_and(|f| f.is_zero());
    if model.rows.is_empty() {
        return model.spec.0.empty.is_some() || zero;
    }
    let value = crate::facts::Cols::of(&model.rows).value;
    zero && (0..model.rows.len()).all(|i| crate::facts::cell_value(&model.rows, i, value).measured().is_some_and(widget_core::Fixed::is_zero))
}

pub fn marks(model: &BreakdownModel, l: &BreakdownLayout, _state: &BreakdownState, cx: &Ctx<'_>, out: &mut Out<Piece>) {
    if says_nothing(model) {
        let said = widget_core::states::Nothing { said: model.spec.0.empty.as_deref(), ranked: false };
        widget_core::states::nothing("breakdown", model.hour, &said, l.body, cx, out);
        return;
    }
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, l.body).name(model.spec.0.label.to_string()).clocked());
    let picture = Key::of(("breakdown", "picture slot"));
    out.moving(Moving { key: picture, x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
    out.group(Key::of(("breakdown", "picture")), l.picture_stamp, |out| {
        draw(&l.picture, picture, cx, out);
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
            draw(&row.marks, row.slot, cx, out);
            let bounds = Rect::new(list.rect.x0, 0.0, list.rect.x1, row.height);
            out.b.node_in(Node::new(node_key(&row.piece), Role::ListItem, bounds).name(row.spoken.name.clone()).value(row.spoken.printed.clone(), row.spoken.spoken.clone()), list_key());
        });
    }
    out.still();
    out.b.set_clip(ClipId::WIDGET);
}
