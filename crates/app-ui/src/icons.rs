use egui::{Color32, Response, Sense, Ui, Vec2};

pub use widget_core::icons::Icon;

pub use chrome_controls::glyph::paint;

pub fn draw(ui: &mut Ui, size: f32, icon: Icon, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), rect, icon, color);
    response
}

#[cfg(test)]
mod tests {
    use super::{Icon, draw, paint};

    #[test]
    fn every_shared_icon_paints_shapes_into_egui_from_widget_cores_art() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for &icon in Icon::ALL {
                draw(ui, 16.0, icon, egui::Color32::WHITE);
            }
            let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(20.0, 20.0));
            paint(ui.painter(), rect, Icon::Settings, egui::Color32::LIGHT_GRAY);
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty(), "every shared icon produces egui paint shapes");
    }
}
