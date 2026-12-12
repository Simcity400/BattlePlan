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

pub fn ring_on(ctx: &egui::Context, id: Id, focused: bool) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>, mut add: impl FnMut(&mut Ui)) {
        note_input(ctx, &events);
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0))), events, ..Default::default() }, |ui| add(ui));
        out.textures_delta.clear();
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn a_control_focused_as_its_menu_opens_shows_no_ring_until_a_key_moves_through_the_menu() {
        let ctx = egui::Context::default();
        let first = Id::new("fog");
        let mut rings = Vec::new();
        let show = |ui: &mut Ui, open: bool, rings: &mut Vec<bool>| {
            let response = ui.interact(Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(34.0, 20.0)), first, egui::Sense::click());
            if open {
                focus_quietly(&response);
            }
            rings.push(ring(&response));
        };
        frame(&ctx, vec![key(egui::Key::Enter)], |ui| show(ui, true, &mut rings));
        frame(&ctx, Vec::new(), |ui| show(ui, false, &mut rings));
        assert!(rings.iter().all(|ring| !ring), "opening a menu by Enter focuses its first control without a ring: {rings:?}");
        rings.clear();
        frame(&ctx, vec![key(egui::Key::Space)], |ui| show(ui, false, &mut rings));
        assert_eq!(rings, vec![true], "the next key shows where focus is");
        rings.clear();
        frame(&ctx, vec![egui::Event::PointerButton { pos: egui::pos2(1.0, 1.0), button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }], |ui| show(ui, false, &mut rings));
        assert_eq!(rings, vec![false], "a pointer press hides the ring");
    }
}
