use std::sync::OnceLock;

pub use chrome_controls::style::ExportBanner as Look;

pub struct Banner<'a> {
    pub look: &'a Look,
    pub width: f32,
    pub text: &'a str,
}

pub type PaintFn = fn(&egui::Context, egui::RawInput, &Banner<'_>) -> egui::FullOutput;

static PAINT: OnceLock<PaintFn> = OnceLock::new();

pub fn register(paint: PaintFn) {
    let _ = PAINT.set(paint);
}

pub fn paint(ctx: &egui::Context, raw: egui::RawInput, banner: &Banner<'_>) -> egui::FullOutput {
    let paint = PAINT.get().expect("the map's export banner was not installed; call viewer_chrome::install()");
    paint(ctx, raw, banner)
}
