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
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(pad, 0.0);
            ui.spacing_mut().interact_size = Vec2::new(height, height);
            ui.add(egui::Button::new(rich_text(tokens, label, c.button_font, text)).wrap_mode(egui::TextWrapMode::Extend).fill(band).stroke(line).corner_radius(corner).min_size(Vec2::new(height, height)))
        })
        .inner;
    if response.has_focus() {
        focus_ring(ui, c, tokens, response.rect, corner);
    }
    response
}

pub fn focus_ring(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, rect: egui::Rect, corner: CornerRadius) {
    ui.painter().rect_stroke(rect, corner, Stroke::new(c.focus_stroke, colour(tokens, c.focus_line)), StrokeKind::Outside);
}
