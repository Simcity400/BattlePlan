use crate::{half, twice};
use egui::{FontId, Painter, Rect, Stroke, StrokeKind, Ui};
use viewer_runtime::export_marks::{Look, Marks};

pub(crate) fn paint(ctx: &egui::Context, raw: egui::RawInput, marks: &Marks<'_>) -> egui::FullOutput {
    ctx.run_ui(raw, |ui| match *marks {
        Marks::Plates { look, size, scale, unverified, date, cut } => plates(ui, look, size, scale, unverified, date, cut),
        Marks::Card { look, size, scale, heading, dates, detail } => card(ui, look, size, scale, [heading, dates, detail]),
    })
}

fn width(size: [u32; 2]) -> f32 {
    size[0] as f32
}

fn height(size: [u32; 2]) -> f32 {
    size[1] as f32
}

fn plates(ui: &Ui, look: &Look, size: [u32; 2], scale: f32, unverified: Option<&str>, date: Option<&str>, cut: Option<&str>) {
    let painter = ui.painter();
    if let Some(text) = unverified {
        banner(painter, look, size, scale, text);
    }
    if let Some(date) = date {
        let galley = painter.layout_no_wrap(date.to_owned(), FontId::proportional(look.date_text_size * scale), look.text);
        let pad_x = look.date_pad_x * scale;
        let pad_y = look.date_pad_y * scale;
        let margin = look.date_margin * scale;
        let pill = egui::vec2(galley.size().x + twice(pad_x), galley.size().y + twice(pad_y));
        let top_left = egui::pos2((width(size) - pill.x - margin).max(margin), margin + if unverified.is_some() { look.date_below_banner * scale } else { 0.0 });
        let rect = Rect::from_min_size(top_left, pill);
        painter.rect_filled(rect, look.plate_radius * scale, look.plate);
        painter.rect_stroke(rect, look.plate_radius * scale, Stroke::new(1.0 * scale, look.plate_edge), StrokeKind::Inside);
        painter.galley(egui::pos2(rect.min.x + pad_x, rect.min.y + pad_y), galley, look.text);
    }
    if let Some(label) = cut {
        let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(look.cut_text_size * scale), look.cut_text);
        let pad_x = look.cut_pad_x * scale;
        let pad_y = look.cut_pad_y * scale;
        let pill = egui::vec2(galley.size().x + twice(pad_x), galley.size().y + twice(pad_y));
        let rect = Rect::from_min_size(egui::pos2(half(width(size) - pill.x).max(look.cut_min_left), height(size) - pill.y - look.cut_bottom * scale), pill);
        painter.rect_filled(rect, look.plate_radius * scale, look.cut);
        painter.galley(egui::pos2(rect.min.x + pad_x, rect.min.y + pad_y), galley, look.cut_text);
    }
}

fn banner(painter: &Painter, look: &Look, size: [u32; 2], scale: f32, text: &str) {
    let pad_x = look.banner_pad_x * scale;
    let pad_y = look.banner_pad_y * scale;
    let galley = painter.layout(format!("UNVERIFIED CONTENT\n{text}"), FontId::proportional(look.banner_text_size * scale), look.banner_text, (width(size) - twice(pad_x)).max(1.0));
    painter.rect_filled(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width(size), galley.size().y + twice(pad_y))), 0.0, look.banner);
    painter.galley(egui::pos2(pad_x, pad_y), galley, look.banner_text);
}

fn card(ui: &Ui, look: &Look, size: [u32; 2], scale: f32, lines: [&str; 3]) {
    let painter = ui.painter();
    let max_w = (width(size) * look.card_width_ratio).max(look.card_min_width);
    let [heading, dates, detail] = lines;
    let galleys = [
        (painter.layout(heading.to_owned(), FontId::proportional(look.card_heading_text_size * scale), look.text, max_w), look.text),
        (painter.layout(dates.to_owned(), FontId::proportional(look.card_dates_text_size * scale), look.card_dates, max_w), look.card_dates),
        (painter.layout(detail.to_owned(), FontId::proportional(look.card_detail_text_size * scale), look.card_detail, max_w), look.card_detail),
    ];
    let gap = look.card_gap * scale;
    let total_h = galleys.iter().map(|(galley, _)| galley.size().y).sum::<f32>() + twice(gap);
    let mut y = half(height(size) - total_h).max(look.card_min_top);
    for (galley, colour) in galleys {
        let x = half(width(size) - galley.size().x).max(look.card_min_left);
        let h = galley.size().y;
        painter.galley(egui::pos2(x, y), galley, colour);
        y += h + gap;
    }
}
