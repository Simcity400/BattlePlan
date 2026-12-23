use crate::twice;
use egui::{FontId, Rect};
use viewer_frame::export_marks::Banner;

pub(crate) fn paint(ctx: &egui::Context, raw: egui::RawInput, banner: &Banner<'_>) -> egui::FullOutput {
    let Banner { look, width, text } = *banner;
    ctx.run_ui(raw, |ui| {
        let painter = ui.painter();
        let galley = painter.layout(format!("UNVERIFIED CONTENT\n{text}"), FontId::proportional(look.text_size), look.ink, (width - twice(look.pad_x)).max(1.0));
        painter.rect_filled(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, galley.size().y + twice(look.pad_y))), 0.0, look.fill);
        painter.galley(egui::pos2(look.pad_x, look.pad_y), galley, look.ink);
    })
}
