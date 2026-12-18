pub const SHIELD: &str = "Header flag shield";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shield {
    pub texture: egui::TextureId,
    pub size: egui::Vec2,
}
