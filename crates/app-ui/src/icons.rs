use egui::{Color32, Response, Sense, Ui, Vec2};

pub use widget_core::icons::Icon;

pub use chrome_controls::glyph::paint;

pub fn draw(ui: &mut Ui, size: f32, icon: Icon, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), rect, icon, color);
    response
}
