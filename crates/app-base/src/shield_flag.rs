use std::sync::Arc;

use content_reader_image::Rgba8Image;
use dashboard_base::catalogue::Catalogue;
use dashboard_base::flags::{Flags, Image, Unavailable};
use dashboard_base::world::country_flags::ShieldStyle;
use serde_json::{Value, json};

pub const SHIELD: &str = "Header flag shield";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shield {
    pub texture: egui::TextureId,
    pub size: egui::Vec2,
}

pub fn style(catalogue: &Catalogue) -> Result<ShieldStyle, String> {
    let style = ShieldStyle::load(catalogue).map_err(|error| error.to_string())?;
    let shield = style.shield();
    if !shield.has_overlay() {
        return Err(format!("{} has no readable overlay (textureFile1)", shield.name()));
    }
    Ok(style)
}

pub fn compose(style: &ShieldStyle, layers: &content_reader_layers::ResolvedLayers, flags: &Flags, handle: &str) -> Result<Image, Unavailable> {
    let refused = Unavailable::new;
    let flag = flags.load_in(handle, style.sets())?;
    let plain = Rgba8Image { width: flag.width, height: flag.height, pixels: flag.rgba };
    let drawn = style.draw(layers, &[&plain], false).map_err(|error| refused(error.to_string()))?;
    let name = format!("{} {}", style.shield().name(), flag.name);
    let drawn = drawn.into_iter().next().ok_or_else(|| refused(format!("{name}: the shield drew nothing")))?;
    Ok(Image { name, width: drawn.width, height: drawn.height, rgba: drawn.pixels, fallback: None })
}

pub fn fit(image: Image, [width, height]: scene_marks::ArtSize) -> Image {
    if image.width == 0 || image.height == 0 {
        return image;
    }
    let scale = (f64::from(width) / f64::from(image.width)).min(f64::from(height) / f64::from(image.height));
    let size = [(f64::from(image.width) * scale).round().max(1.0) as u32, (f64::from(image.height) * scale).round().max(1.0) as u32];
    image.sized(size)
}

struct Drawn {
    texture: egui::TextureHandle,
    width: u32,
    height: u32,
    bytes: usize,
}

#[derive(Default)]
pub struct HeaderShield {
    key: Option<(u64, Arc<str>, scene_marks::ArtSize)>,
    shown: Option<Result<Drawn, String>>,
    pub composed: u64,
}

impl HeaderShield {
    pub fn want(&mut self, source: u64, art: &Arc<str>, size: scene_marks::ArtSize) -> bool {
        if self.key.as_ref().is_some_and(|(from, held, at)| *from == source && held == art && *at == size) {
            return false;
        }
        self.key = Some((source, Arc::clone(art), size));
        self.shown = None;
        true
    }

    pub fn clear(&mut self) {
        self.key = None;
        self.shown = None;
    }

    pub fn finish(&mut self, ctx: &egui::Context, source: u64, art: &Arc<str>, size: scene_marks::ArtSize, result: Result<Image, String>) -> Option<String> {
        if !self.key.as_ref().is_some_and(|(from, held, at)| *from == source && held == art && *at == size) {
            return None;
        }
        match result {
            Ok(image) => {
                let pixels = egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
                let texture = ctx.load_texture(format!("header shield {art}"), pixels, egui::TextureOptions::LINEAR);
                self.shown = Some(Ok(Drawn { texture, width: image.width, height: image.height, bytes: image.rgba.len() }));
                self.composed += 1;
                None
            }
            Err(why) => {
                let reason = format!("{SHIELD}: {why}");
                self.shown = Some(Err(reason.clone()));
                Some(reason)
            }
        }
    }

    pub fn pending(&self) -> bool {
        self.key.is_some() && self.shown.is_none()
    }

    pub fn shown(&self) -> Option<Shield> {
        match &self.shown {
            Some(Ok(drawn)) => Some(Shield { texture: drawn.texture.id(), size: egui::vec2(drawn.width as f32, drawn.height as f32) }),
            _ => None,
        }
    }

    pub fn snapshot(&self) -> Value {
        let art = self.key.as_ref().map(|(_, art, _)| art.as_ref());
        match &self.shown {
            Some(Ok(drawn)) => json!({ "art": art, "state": "drawn", "width": drawn.width, "height": drawn.height, "bytes": drawn.bytes, "composed": self.composed }),
            Some(Err(why)) => json!({ "art": art, "state": "refused", "reason": why, "composed": self.composed }),
            None if art.is_some() => json!({ "art": art, "state": "pending", "composed": self.composed }),
            None => json!({ "art": art, "state": "none", "composed": self.composed }),
        }
    }
}
