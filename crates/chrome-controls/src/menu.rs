use egui::{Color32, Id, Margin, Rect, Response, Sense, Stroke, Ui, Vec2};
use scene_style::{ChromeStyle, Tokens, TypeRole};

use crate::metrics::{Density, menu};
use crate::text::{colour, font_id, radius};

pub fn plate(c: &ChromeStyle, tokens: &Tokens) -> Color32 {
    let grounded = tokens.colour(c.overlay_plate).over(tokens.colour(c.overlay_ground));
    Color32::from_rgba_unmultiplied(grounded.srgb.r, grounded.srgb.g, grounded.srgb.b, scene_style::pack_alpha(grounded.alpha))
}

pub fn popover<R>(ctx: &egui::Context, c: &ChromeStyle, tokens: &Tokens, id: Id, anchor: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let width = c.widget_menu_min_width;
    let at = egui::pos2(anchor.right() - width, anchor.bottom() + c.popover_gap);
    let pad = menu(c, Density::Menu).popover_pad.round().clamp(0.0, f32::from(i8::MAX)) as i8;
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(plate(c, tokens))
                .stroke(Stroke::new(c.control_stroke, colour(tokens, c.overlay_line)))
                .corner_radius(radius(tokens, c.overlay_radius))
                .inner_margin(Margin::same(pad))
                .show(ui, |ui| {
                    ui.set_width(width - 2.0 * f32::from(pad));
                    ui.spacing_mut().item_spacing.y = c.menu_item_gap;
                    add(ui)
                })
                .inner
        })
        .inner
}

pub fn row(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, label: &str) -> Response {
    let spacing = menu(c, Density::Menu);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), spacing.row_height), Sense::click());
    let painter = ui.painter();
    if response.hovered() || crate::focus::ring(&response) {
        painter.rect_filled(rect, radius(tokens, c.chip_radius), colour(tokens, c.row_hover_band));
    }
    painter.text(egui::pos2(rect.left() + spacing.pad_x, rect.center().y), egui::Align2::LEFT_CENTER, label, font_id(tokens, TypeRole::Label), colour(tokens, c.overlay_ink));
    crate::access::button(&response, label, crate::Availability::Open);
    response
}

pub fn choices(ctx: &egui::Context, c: &ChromeStyle, tokens: &Tokens, id: Id, anchor: Rect, items: &[&str]) -> Option<usize> {
    popover(ctx, c, tokens, id, anchor, |ui| items.iter().enumerate().fold(None, |chosen, (at, item)| if row(ui, c, tokens, item).clicked() { Some(at) } else { chosen }))
}
