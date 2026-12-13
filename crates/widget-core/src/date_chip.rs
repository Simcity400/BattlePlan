use std::hash::Hash;

use scene_marks::{Color, Key, Point, Rect, RectStyle};

use crate::ctx::{Ctx, baseline};
use crate::out::Out;
use crate::states::{SlottedDate, slotted_date};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Playhead,
    Hover,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DateChip {
    pub date: SlottedDate,
    pub rect: Rect,
}

impl DateChip {
    pub fn clearance(&self, cx: &Ctx<'_>) -> (f32, f32) {
        let clear = cx.styles.date_chip.clear;
        (self.rect.x0 - clear, self.rect.x1 + clear)
    }

    pub fn clear_of(&self, hover: Option<&DateChip>, cx: &Ctx<'_>) -> bool {
        hover.is_none_or(|h| {
            let (left, right) = h.clearance(cx);
            self.rect.x1 <= left || self.rect.x0 >= right
        })
    }
}

pub fn place(hour: i32, year: bool, x: f32, room: Rect, prior: Option<&DateChip>, cx: &Ctx<'_>) -> DateChip {
    let st = &cx.styles.date_chip;
    let label = crate::date::format_day(hour);
    let date = match prior.filter(|c| c.date.label == label) {
        Some(c) => c.date.clone(),
        None => slotted_date(hour, year, st.font, cx, prior.map(|c| &c.date)),
    };
    let w = (date.width + st.pad + st.pad).ceil();
    let x0 = (x - f32::midpoint(w, 0.0)).round().min(room.x1 - w).max(room.x0);
    let y0 = (room.centre().y - f32::midpoint(st.height, 0.0)).round();
    DateChip { date, rect: Rect::new(x0, y0, x0 + w, y0 + st.height) }
}

pub fn marks<T: Hash + Clone>(key: Key, chip: &DateChip, look: Look, cx: &Ctx<'_>, out: &mut Out<T>) {
    let st = &cx.styles.date_chip;
    let (plate, edge, ink): (Color, Color, Color) = match look {
        Look::Playhead => (cx.ink(st.playhead_plate), cx.ink(st.playhead_edge), cx.ink(st.playhead_ink)),
        Look::Hover => (cx.tokens.colour(st.hover_plate).over(cx.tokens.colour(st.hover_ground)).into(), cx.ink(st.hover_edge), cx.ink(st.hover_ink)),
    };
    let r = chip.rect;
    out.b.rect(key.child("plate"), r, &RectStyle::fill(plate).radius(st.radius).stroke(cx.hairline(), edge));
    let x = r.x0 + st.pad;
    for (i, (text, at)) in chip.date.parts.iter().enumerate() {
        out.b.text(key.child(("text", i)), Point::new((x + at).round(), baseline(r.y0, r.height(), text)), text, ink);
    }
}
