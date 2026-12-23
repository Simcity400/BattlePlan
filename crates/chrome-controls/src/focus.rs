use egui::{CornerRadius, Id, Rect, Response, Stroke, StrokeKind, Ui};
use scene_style::Tokens;

use crate::text::colour;

fn led_key() -> Id {
    Id::new("chrome controls keyboard led")
}

fn quiet_key() -> Id {
    Id::new("chrome controls quiet focus")
}

pub fn note_input(ctx: &egui::Context, events: &[egui::Event]) {
    let led = events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { pressed: true, .. } => Some(false),
        egui::Event::Key { pressed: true, .. } | egui::Event::AccessKitActionRequest(_) => Some(true),
        _ => None,
    });
    if let Some(led) = led {
        ctx.data_mut(|data| {
            data.insert_temp(led_key(), led);
            data.remove::<Id>(quiet_key());
        });
    }
}

pub fn keyboard_led(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(led_key())).unwrap_or(true)
}

pub fn focus_quietly(response: &Response) {
    response.request_focus();
    response.ctx.data_mut(|data| data.insert_temp(quiet_key(), response.id));
}

pub fn ring(response: &Response) -> bool {
    ring_on(&response.ctx, response.id, response.has_focus())
}

pub(crate) fn ring_on(ctx: &egui::Context, id: Id, focused: bool) -> bool {
    focused && keyboard_led(ctx) && ctx.data(|data| data.get_temp::<Id>(quiet_key())) != Some(id)
}

pub fn ring_shapes(tokens: &Tokens, rect: Rect, corner: CornerRadius, inset: bool) -> [egui::Shape; 2] {
    let from = scene_marks::Rect::new(rect.left(), rect.top(), rect.right(), rect.bottom());
    scene_controls::paint::ring_bands(tokens, from, f32::from(corner.nw.max(corner.ne)), 1.0, inset).map(|band| {
        let r = band.rect;
        let at = Rect::from_min_max(egui::pos2(r.x0, r.y0), egui::pos2(r.x1, r.y1));
        let round = CornerRadius::same(band.radius.round().clamp(0.0, f32::from(u8::MAX)) as u8);
        egui::Shape::rect_stroke(at, round, Stroke::new(band.width, colour(tokens, band.colour)), StrokeKind::Inside)
    })
}

pub fn paint_ring(ui: &Ui, tokens: &Tokens, rect: Rect, corner: CornerRadius, inset: bool) {
    ui.painter().extend(ring_shapes(tokens, rect, corner, inset));
}
