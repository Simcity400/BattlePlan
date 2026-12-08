use egui::{CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use scene_style::{ChromeStyle, Tokens, TypeRole};

use crate::metrics::{self, Density};
use crate::scene::Live;
use crate::state::{Availability, Toggle};
use crate::text::{colour, rich_text};
use crate::{access, focus};

pub fn paint(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, rect: Rect, value: Toggle, live: Live) {
    let fade = if live.held { c.disabled_opacity } else { 1.0 };
    let ink = |role| colour(tokens, role).gamma_multiply(fade);
    let size = metrics::switch(c);
    let round = CornerRadius::same((rect.height() / 2.0).round().clamp(0.0, f32::from(u8::MAX)) as u8);
    let painter = ui.painter();
    if value == Toggle::On {
        painter.rect_filled(rect, round, ink(c.switch_on_band));
    } else {
        let band = if !live.held && (live.hovered || live.ring) { c.button_hover_band } else { c.switch_band };
        painter.rect_filled(rect, round, ink(band));
        painter.rect_stroke(rect, round, Stroke::new(c.control_stroke, ink(c.switch_line)), StrokeKind::Inside);
    }
    let knob = size.knob / 2.0;
    let x = match value {
        Toggle::On => rect.right() - size.inset - knob,
        Toggle::Off => rect.left() + size.inset + knob,
        Toggle::Unknown => rect.center().x,
    };
    painter.circle_filled(egui::pos2(x, rect.center().y), knob, ink(c.switch_knob_tint));
    if live.ring {
        focus::paint_ring(ui, c, tokens, rect, round);
    }
}

fn live(response: &Response, availability: Availability<'_>) -> Live {
    Live { hovered: response.hovered(), pressed: response.is_pointer_button_down_on(), ring: focus::ring(response), held: !availability.open() }
}

pub fn switch(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, value: Toggle, label: &str, availability: Availability<'_>) -> Response {
    let size = metrics::switch(c);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(size.width, size.height), if availability.open() { Sense::click() } else { Sense::hover() });
    let shown = if response.clicked() { Toggle::from(value.flipped()) } else { value };
    paint(ui, c, tokens, rect, shown, live(&response, availability));
    access::toggle(&response, label, shown, availability);
    response
}

pub fn switch_row(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, label: &str, detail: Option<&str>, value: Toggle, availability: Availability<'_>) -> Option<bool> {
    let row = metrics::row(c, Density::Menu);
    let size = metrics::switch(c);
    let open = availability.open();
    let width = ui.available_width();
    let label_text = egui::WidgetText::from(rich_text(tokens, label, row.label, colour(tokens, c.overlay_ink))).into_galley(ui, Some(egui::TextWrapMode::Wrap), (width - size.width - row.gap).max(0.0), egui::TextStyle::Body);
    let detail_text = detail.map(|detail| egui::WidgetText::from(rich_text(tokens, detail, TypeRole::Label, colour(tokens, c.quiet_ink))).into_galley(ui, Some(egui::TextWrapMode::Wrap), (width - size.width - row.gap).max(0.0), egui::TextStyle::Small));
    let words = label_text.size().y + detail_text.as_ref().map_or(0.0, |text| text.size().y);
    let height = words.max(row.height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), if open { Sense::click() } else { Sense::hover() });
    let flipped = response.clicked();
    let shown = if flipped { Toggle::from(value.flipped()) } else { value };
    let track = Rect::from_min_size(egui::pos2(rect.right() - size.width, rect.center().y - size.height / 2.0), Vec2::new(size.width, size.height));
    let fade = if open { 1.0 } else { c.disabled_opacity };
    let mut top = rect.center().y - words / 2.0;
    let painter = ui.painter();
    let label_height = label_text.size().y;
    painter.galley(egui::pos2(rect.left(), top), label_text, colour(tokens, c.overlay_ink).gamma_multiply(fade));
    top += label_height;
    if let Some(text) = detail_text {
        painter.galley(egui::pos2(rect.left(), top), text, colour(tokens, c.quiet_ink));
    }
    paint(ui, c, tokens, track, shown, live(&response, availability));
    access::toggle(&response, label, shown, availability);
    if let Some(detail) = detail {
        response.ctx.accesskit_node_builder(response.id, |node| {
            if availability.open() {
                node.set_description(detail);
            }
        });
    }
    flipped.then(|| value.flipped())
}
