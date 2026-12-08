use egui::{Color32, CornerRadius, Response, Stroke, StrokeKind, Ui, Vec2};
use scene_style::{ChromeStyle, Tokens};

use crate::text::{colour, radius, rich_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Regular,
    Small,
}

pub fn button(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, kind: Kind, size: Size, label: &str) -> Response {
    let ink = |role| colour(tokens, role);
    let (band, text) = match kind {
        Kind::Primary => (ink(c.primary_band), ink(c.primary_ink)),
        Kind::Secondary => (ink(c.button_band), ink(c.button_ink)),
        Kind::Quiet => (Color32::TRANSPARENT, ink(c.quiet_ink)),
        Kind::Danger => (ink(c.danger_band).gamma_multiply(c.danger_opacity), ink(c.danger_ink)),
    };
    let (height, pad) = match size {
        Size::Regular => (c.button_height, c.button_pad_x),
        Size::Small => (c.button_small_height, c.button_small_pad_x),
    };
    let line = if kind == Kind::Secondary { Stroke::new(c.control_stroke, ink(c.control_line)) } else { Stroke::NONE };
    let corner = radius(tokens, c.chip_radius);
    let held = (ui.spacing().button_padding, ui.spacing().interact_size);
    ui.spacing_mut().button_padding = Vec2::new(pad, 0.0);
    ui.spacing_mut().interact_size = Vec2::new(height, height);
    let response = ui.add(egui::Button::new(rich_text(tokens, label, c.button_font, text)).wrap_mode(egui::TextWrapMode::Extend).fill(band).stroke(line).corner_radius(corner).min_size(Vec2::new(height, height)));
    (ui.spacing_mut().button_padding, ui.spacing_mut().interact_size) = held;
    if response.has_focus() {
        focus_ring(ui, c, tokens, response.rect, corner);
    }
    response
}

pub fn focus_ring(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, rect: egui::Rect, corner: CornerRadius) {
    ui.painter().rect_stroke(rect, corner, Stroke::new(c.focus_stroke, colour(tokens, c.focus_line)), StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_in_a_wrapping_row_move_to_the_next_line_instead_of_running_past_the_edge() {
        let scale = scene_style::Scale::new(1.0).expect("unit scale");
        let tokens = Tokens::resolve(scene_style::Theme::dark(), scale);
        let c = scene_style::FamilyStyles::at(scale).chrome;
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(200.0, 200.0));
        let mut rects = Vec::new();
        for _ in 0..2 {
            rects.clear();
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for label in ["Recordings Folder", "Choose Folder", "Details"] {
                        rects.push(button(ui, &c, &tokens, Kind::Secondary, Size::Small, label).rect);
                    }
                });
            });
            output.textures_delta.clear();
        }
        assert!(rects.iter().all(|rect| rect.right() <= screen.right() + 0.5), "every button stays inside the row: {rects:?}");
        assert!(rects.last().unwrap().top() > rects[0].top(), "the button that doesn't fit starts the next line: {rects:?}");
    }
}
