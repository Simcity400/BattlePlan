use egui::{Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use scene_style::{ChromeStyle, ColourRole, Tokens};

use crate::glyph::{self, Icon};
use crate::metrics::{self, ButtonSize, Density};
use crate::state::Availability;
use crate::text::{colour, radius, rich_text};
use crate::{access, focus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
    Danger,
    Link,
}

pub type Size = ButtonSize;

#[derive(Clone, Copy, Debug)]
pub struct Button<'a> {
    pub kind: Kind,
    pub size: Size,
    pub label: &'a str,
    pub leading: Option<Icon>,
    pub availability: Availability<'a>,
}

impl<'a> Button<'a> {
    pub const fn new(kind: Kind, size: Size, label: &'a str) -> Self {
        Self { kind, size, label, leading: None, availability: Availability::Open }
    }

    pub const fn leading(self, icon: Icon) -> Self {
        Self { leading: Some(icon), ..self }
    }

    pub const fn held(self, availability: Availability<'a>) -> Self {
        Self { availability, ..self }
    }
}

pub fn ink(c: &ChromeStyle, kind: Kind) -> ColourRole {
    match kind {
        Kind::Primary => c.primary_ink,
        Kind::Secondary => c.button_ink,
        Kind::Quiet => c.quiet_ink,
        Kind::Danger => c.danger_ink,
        Kind::Link => ColourRole::AccentInk,
    }
}

pub fn button(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, kind: Kind, size: Size, label: &str) -> Response {
    press(ui, c, tokens, Density::Regular, &Button::new(kind, size, label))
}

pub fn press(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, density: Density, button: &Button<'_>) -> Response {
    let open = button.availability.open();
    let shown = |role| {
        let ink = colour(tokens, role);
        if open { ink } else { ink.gamma_multiply(c.disabled_opacity) }
    };
    let control = metrics::button(c, density, button.size);
    let ink = shown(ink(c, button.kind));
    let galley = egui::WidgetText::from(rich_text(tokens, button.label, c.button_font, ink)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
    let text = galley.size().x;
    let glyph = metrics::icon_button(c, density).glyph;
    let lead = button.leading.map_or(0.0, |_| glyph + c.edit_button_gap);
    let width = (control.pad_x + lead + text + control.pad_x).max(control.height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, control.height), if open { Sense::click() } else { Sense::hover() });
    let corner = radius(tokens, c.chip_radius);
    let ring = focus::ring(&response);
    let band = match button.kind {
        Kind::Primary => Some(shown(c.primary_band)),
        Kind::Danger => Some(shown(c.danger_band).gamma_multiply(c.danger_opacity)),
        _ if !open => (button.kind == Kind::Secondary).then(|| shown(c.button_band)),
        _ if response.is_pointer_button_down_on() => Some(shown(c.button_press_band)),
        _ if response.hovered() || ring => Some(shown(c.button_hover_band)),
        Kind::Secondary => Some(shown(c.button_band)),
        Kind::Quiet | Kind::Link => None,
    };
    let painter = ui.painter();
    if let Some(band) = band {
        painter.rect_filled(rect, corner, band);
    }
    if button.kind == Kind::Secondary {
        painter.rect_stroke(rect, corner, Stroke::new(c.control_stroke, shown(c.control_line)), StrokeKind::Inside);
    }
    let mut left = rect.left() + control.pad_x;
    if let Some(icon) = button.leading {
        glyph::paint(painter, Rect::from_center_size(egui::pos2(left + glyph / 2.0, rect.center().y), Vec2::splat(glyph)), icon, ink);
        left += lead;
    }
    painter.galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, ink);
    if ring {
        focus::paint_ring(ui, c, tokens, rect, corner);
    }
    match button.kind {
        Kind::Link => access::link(&response, button.label),
        _ => access::button(&response, button.label, button.availability),
    }
    response
}

pub fn icon_button(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, size: metrics::IconButton, icon: Icon, name: &str, availability: Availability<'_>) -> Response {
    let open = availability.open();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size.hit), if open { Sense::click() } else { Sense::hover() });
    let corner = radius(tokens, c.chip_radius);
    let ring = focus::ring(&response);
    let active = open && (response.hovered() || ring);
    let painter = ui.painter();
    if open && response.is_pointer_button_down_on() {
        painter.rect_filled(rect, corner, colour(tokens, c.button_press_band));
    } else if active {
        painter.rect_filled(rect, corner, colour(tokens, c.row_hover_band));
    }
    let ink = match (open, active) {
        (false, _) => colour(tokens, c.overlay_quiet_ink).gamma_multiply(c.disabled_opacity),
        (true, true) => colour(tokens, c.overlay_ink),
        (true, false) => colour(tokens, c.overlay_quiet_ink),
    };
    glyph::paint(painter, Rect::from_center_size(rect.center(), Vec2::splat(size.glyph)), icon, ink);
    if ring {
        focus::paint_ring(ui, c, tokens, rect, corner);
    }
    access::button(&response, name, availability);
    response
}

pub fn label(tokens: &Tokens, c: &ChromeStyle, text: &str, ink: ColourRole) -> egui::RichText {
    rich_text(tokens, text, c.button_font, colour(tokens, ink))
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
