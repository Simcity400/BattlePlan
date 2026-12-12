use egui::{CornerRadius, Rect, Response, Sense, Stroke, Ui, Vec2};
use scene_style::{ChromeStyle, Tokens, TypeRole};

use crate::metrics::{self, Density};
use crate::state::Availability;
use crate::text::{colour, rich_text};
use crate::{access, focus};

pub fn radio_row(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, label: &str, detail: Option<&str>, selected: bool, availability: Availability<'_>) -> Response {
    let row = metrics::row(c, Density::Menu);
    let size = metrics::switch(c).height;
    let open = availability.open();
    let fade = if open { 1.0 } else { c.disabled_opacity };
    let width = ui.available_width();
    let room = (width - size - row.gap).max(0.0);
    let title = egui::WidgetText::from(rich_text(tokens, label, row.label, colour(tokens, c.overlay_ink).gamma_multiply(fade))).into_galley(ui, Some(egui::TextWrapMode::Wrap), room, egui::TextStyle::Body);
    let note = detail.map(|detail| egui::WidgetText::from(rich_text(tokens, detail, TypeRole::Label, colour(tokens, c.quiet_ink).gamma_multiply(fade))).into_galley(ui, Some(egui::TextWrapMode::Wrap), room, egui::TextStyle::Small));
    let words = title.size().y + note.as_ref().map_or(0.0, |note| note.size().y);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, words.max(row.height)), if open { Sense::click() } else { Sense::hover() });
    let ring = focus::ring(&response);
    let centre = egui::pos2(rect.left() + size / 2.0, rect.top() + title.size().y.max(size) / 2.0);
    let painter = ui.painter();
    let line = if open && (response.hovered() || ring) { c.focus_line } else { c.control_line };
    painter.circle(centre, size / 2.0, colour(tokens, c.switch_band).gamma_multiply(fade), Stroke::new(c.control_stroke, colour(tokens, line).gamma_multiply(fade)));
    if selected {
        painter.circle_filled(centre, c.switch_knob_size / 2.0 - c.control_stroke, colour(tokens, c.switch_on_band).gamma_multiply(fade));
    }
    if ring {
        focus::paint_ring(ui, tokens, Rect::from_center_size(centre, Vec2::splat(size)), CornerRadius::same((size / 2.0).round() as u8), false);
    }
    let left = rect.left() + size + row.gap;
    let title_height = title.size().y;
    painter.galley(egui::pos2(left, rect.top()), title, colour(tokens, c.overlay_ink));
    if let Some(note) = note {
        painter.galley(egui::pos2(left, rect.top() + title_height), note, colour(tokens, c.quiet_ink));
    }
    access::choice(&response, label, selected, availability);
    response
}
