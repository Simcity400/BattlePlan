use egui::{Color32, Frame, Id, Margin, Rect, Response, Sense, Stroke, Ui, Vec2, emath::RectAlign};
use scene_style::{ChromeStyle, FloatingSurface, Material, Tokens, TypeRole};

use crate::metrics::{Density, menu};
use crate::style::{paint, shadow_of};
use crate::text::{colour, font_id, radius};

pub fn surface_frame(c: &ChromeStyle, tokens: &Tokens, material: Material) -> Frame {
    let fill = if material.solid { material.flat_tint.with_alpha(1.0) } else { material.tint.over(tokens.colour(c.overlay_ground)) };
    Frame::new()
        .fill(paint(fill))
        .stroke(Stroke::new(material.edge_width, colour(tokens, c.overlay_edge)))
        .corner_radius(material.radius)
        .shadow(shadow_of(&material.shadow[0]))
}

pub fn highlight(painter: &egui::Painter, frame: Frame, rect: Rect, ink: Color32) {
    let left = rect.left() + f32::from(frame.corner_radius.nw);
    let right = rect.right() - f32::from(frame.corner_radius.ne);
    if ink.a() > 0 && left < right {
        painter.hline(left..=right, rect.top() + frame.stroke.width / 2.0, Stroke::new(frame.stroke.width, ink));
    }
}

pub fn popover<R>(ctx: &egui::Context, c: &ChromeStyle, tokens: &Tokens, id: Id, anchor: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pad = menu(c, Density::Menu).popover_pad.round().clamp(0.0, f32::from(i8::MAX)) as i8;
    let frame = surface_frame(c, tokens, tokens.floating_material(FloatingSurface::Menu)).inner_margin(Margin::same(pad));
    let bounds = ctx.content_rect().shrink(c.popover_gap);
    let size = egui::AreaState::load(ctx, id).and_then(|state| state.size).unwrap_or_default();
    let aligns = [RectAlign::BOTTOM_END, RectAlign::TOP_END];
    let align = RectAlign::find_best_align(aligns.into_iter(), bounds, anchor, c.popover_gap, size).unwrap_or(aligns[0]);
    let (pivot, at) = align.pivot_pos(&anchor, c.popover_gap);
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .constrain_to(bounds)
        .pivot(pivot)
        .fixed_pos(at)
        .show(ctx, |ui| {
            if ui.is_sizing_pass() {
                ctx.request_discard("place the menu using its measured size");
            }
            let shown = frame.show(ui, |ui| {
                ui.set_width(c.widget_menu_min_width - frame.total_margin().sum().x);
                ui.spacing_mut().item_spacing.y = c.menu_item_gap;
                add(ui)
            });
            highlight(ui.painter(), frame, shown.response.rect, colour(tokens, c.overlay_highlight));
            shown.inner
        })
        .inner
}

pub fn row(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, label: &str) -> Response {
    let spacing = menu(c, Density::Menu);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), spacing.row_height), Sense::click());
    let painter = ui.painter();
    if response.hovered() || crate::focus::ring(&response) {
        painter.rect_filled(rect, radius(tokens, c.control_radius), colour(tokens, c.row_hover_band));
    }
    painter.text(egui::pos2(rect.left() + spacing.pad_x, rect.center().y), egui::Align2::LEFT_CENTER, label, font_id(tokens, TypeRole::Label), colour(tokens, c.overlay_ink));
    crate::access::button(&response, label, crate::Availability::Open);
    response
}

pub fn choices(ctx: &egui::Context, c: &ChromeStyle, tokens: &Tokens, id: Id, anchor: Rect, items: &[&str]) -> Option<usize> {
    popover(ctx, c, tokens, id, anchor, |ui| {
        let font = font_id(tokens, TypeRole::Label);
        let pad = menu(c, Density::Menu).pad_x;
        for item in items {
            let label = ui.painter().layout_no_wrap((*item).to_owned(), font.clone(), colour(tokens, c.overlay_ink));
            ui.set_min_width(label.size().x + 2.0 * pad);
        }
        let mut chosen = None;
        for (at, item) in items.iter().enumerate() {
            if row(ui, c, tokens, item).clicked() {
                chosen = Some(at);
            }
        }
        chosen
    })
}
