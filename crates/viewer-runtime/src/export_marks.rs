use std::sync::OnceLock;

pub use chrome_controls::style::ExportPlates as Look;

pub enum Marks<'a> {
    Plates { look: &'a Look, size: [u32; 2], scale: f32, unverified: Option<&'a str>, date: Option<&'a str>, cut: Option<&'a str> },
    Card { look: &'a Look, size: [u32; 2], scale: f32, heading: &'a str, dates: &'a str, detail: &'a str },
}

impl Marks<'_> {
    pub fn ground(&self) -> Option<egui::Color32> {
        match self {
            Marks::Plates { .. } => None,
            Marks::Card { look, .. } => Some(look.card),
        }
    }
}

pub type PaintFn = fn(&egui::Context, egui::RawInput, &Marks<'_>) -> egui::FullOutput;

static PAINT: OnceLock<PaintFn> = OnceLock::new();

pub fn register(paint: PaintFn) {
    let _ = PAINT.set(paint);
}

pub fn paint(ctx: &egui::Context, raw: egui::RawInput, marks: &Marks<'_>) -> egui::FullOutput {
    let paint = PAINT.get().expect("the map's export marks were not installed; call viewer_chrome::install()");
    paint(ctx, raw, marks)
}
