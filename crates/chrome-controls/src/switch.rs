use egui::{CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use scene_style::{ChromeStyle, Tokens};

use crate::metrics::{self, Density};
use crate::scene::Live;
use crate::state::{Availability, Toggle};
use crate::text::{colour, rich_text};
use crate::{access, focus, scene, style};

pub fn paint(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, rect: Rect, value: Toggle, live: Live) {
    let fade = if live.held { c.disabled_opacity } else { 1.0 };
    let ink = |role| colour(tokens, role).gamma_multiply(fade);
    let size = metrics::switch(c);
    let round = CornerRadius::same((rect.height() / 2.0).round().clamp(0.0, f32::from(u8::MAX)) as u8);
    let painter = ui.painter();
    let band = style::paint(scene::switch_fill(c, tokens, value, live)).gamma_multiply(fade);
    painter.rect_filled(rect, round, band);
    if value != Toggle::On {
        painter.rect_stroke(rect, round, Stroke::new(c.control_stroke, ink(c.switch_line)), StrokeKind::Inside);
    }
    let knob = size.knob / 2.0;
    let x = match value {
        Toggle::On => rect.right() - size.inset - knob,
        Toggle::Off => rect.left() + size.inset + knob,
        Toggle::Unknown => rect.center().x,
    };
    let centre = egui::pos2(x, rect.center().y);
    if !live.held {
        style::control_shadow(painter, tokens, Rect::from_center_size(centre, Vec2::splat(size.knob)), round);
    }
    painter.circle_filled(centre, knob, ink(scene::switch_knob(c, tokens, value)));
    if live.ring {
        focus::paint_ring(ui, tokens, rect, round, false);
    }
}

fn live(response: &Response, availability: Availability<'_>) -> Live {
    Live { hovered: response.hovered(), pressed: response.is_pointer_button_down_on(), ring: focus::ring(response), held: !availability.open(), ..Default::default() }
}

pub fn switch(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, value: Toggle, label: &str, availability: Availability<'_>) -> Response {
    let size = metrics::switch(c);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(size.width, size.height), if availability.open() { Sense::click() } else { Sense::hover() });
    let shown = if response.clicked() { Toggle::from(value.flipped()) } else { value };
    paint(ui, c, tokens, rect, shown, live(&response, availability));
    access::toggle(&response, label, shown, availability);
    response
}

pub fn switch_row(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, label: &str, value: Toggle, availability: Availability<'_>) -> (Response, Option<bool>) {
    let row = metrics::row(c, Density::Menu);
    let size = metrics::switch(c);
    let open = availability.open();
    let width = ui.available_width();
    let fade = if open { 1.0 } else { c.disabled_opacity };
    let text = egui::WidgetText::from(rich_text(tokens, label, row.label, colour(tokens, c.overlay_ink).gamma_multiply(fade))).into_galley(ui, Some(egui::TextWrapMode::Wrap), (width - size.width - row.gap).max(0.0), egui::TextStyle::Body);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, text.size().y.max(row.height)), if open { Sense::click() } else { Sense::hover() });
    let flipped = response.clicked();
    let shown = if flipped { Toggle::from(value.flipped()) } else { value };
    let track = Rect::from_min_size(egui::pos2(rect.right() - size.width, rect.center().y - size.height / 2.0), Vec2::new(size.width, size.height));
    let ink = colour(tokens, c.overlay_ink).gamma_multiply(fade);
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - text.size().y / 2.0), text, ink);
    paint(ui, c, tokens, track, shown, live(&response, availability));
    access::toggle(&response, label, shown, availability);
    (response, flipped.then(|| value.flipped()))
}
