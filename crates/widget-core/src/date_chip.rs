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

pub fn place_after(hour: i32, year: bool, x: f32, room: Rect, prior: Option<&DateChip>, cx: &Ctx<'_>) -> DateChip {
    let chip = place(hour, year, x, room, prior, cx);
    let w = chip.rect.width();
    let x0 = (x - f32::midpoint(cx.styles.date_chip.height, 0.0)).round().min(room.x1 - w).max(room.x0);
    DateChip { rect: Rect::new(x0, chip.rect.y0, x0 + w, chip.rect.y1), ..chip }
}

pub fn place_clear(hour: i32, year: bool, x: f32, room: Rect, prior: Option<&DateChip>, avoid: &[(f32, f32)], cx: &Ctx<'_>) -> Option<DateChip> {
    let full = place(hour, year, x, room, prior, cx);
    if let Some(chip) = cleared(&full, x, room, avoid, cx) {
        return Some(chip);
    }
    let st = &cx.styles.date_chip;
    let short = crate::date::game_date(hour).map(|d| {
        let date = crate::states::plain_date(d.year.to_string(), st.font, cx);
        let w = (date.width + st.pad + st.pad).ceil();
        let x0 = (x - f32::midpoint(w, 0.0)).round().min(room.x1 - w).max(room.x0);
        DateChip { date, rect: Rect::new(x0, full.rect.y0, x0 + w, full.rect.y1) }
    });
    short.and_then(|chip| cleared(&chip, x, room, avoid, cx))
}

fn cleared(chip: &DateChip, x: f32, room: Rect, avoid: &[(f32, f32)], cx: &Ctx<'_>) -> Option<DateChip> {
    let clear = cx.styles.date_chip.clear;
    let w = chip.rect.width();
    let free = |x0: f32| avoid.iter().all(|&(a, b)| x0 + w + clear <= a || x0 - clear >= b);
    if free(chip.rect.x0) {
        return Some(chip.clone());
    }
    let (lo, hi) = ((x - w).max(room.x0).ceil(), x.min(room.x1 - w).floor());
    let edges = avoid.iter().flat_map(|&(a, b)| [(a - clear - w).floor(), (b + clear).ceil()]);
    let x0 = edges.filter(|&x0| x0 >= lo && x0 <= hi && free(x0)).min_by(|p, q| (p - chip.rect.x0).abs().total_cmp(&(q - chip.rect.x0).abs()))?;
    Some(DateChip { rect: Rect::new(x0, chip.rect.y0, x0 + w, chip.rect.y1), ..chip.clone() })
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
