use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{ArtId, ArtSize, Color, Key, Point, Rect, RectStyle};
use scene_style::{ColourRole, TypeRole};

use crate::ctx::{Ctx, baseline};
use crate::out::Out;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Art {
    pub handle: Arc<str>,
    pub short: Arc<str>,
}

pub const MISSING_PREFIX: &str = "missing/1/";

impl Art {
    pub fn new(handle: impl Into<Arc<str>>, short: impl Into<Arc<str>>) -> Self {
        Self { handle: handle.into(), short: short.into() }
    }

    pub fn missing(what: &str, why: &str) -> Self {
        Self { handle: format!("{MISSING_PREFIX}{why}").into(), short: what.into() }
    }

    pub fn why_missing(&self) -> Option<&str> {
        self.handle.strip_prefix(MISSING_PREFIX)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArtLook {
    pub size: ArtSize,
    pub luminance: f32,
    pub opaque: bool,
}

impl ArtLook {
    pub fn of(size: ArtSize, rgba: &[u8]) -> Option<Self> {
        let luminance = luminance_of(rgba)?;
        Some(Self { size, luminance, opaque: scene_style::art_opaque(rgba) })
    }
}

pub use scene_style::{art_lift as lift, art_luminance as luminance_of};

pub fn contained(rect: Rect, [width, height]: ArtSize) -> Rect {
    if width == 0 || height == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / width as f32).min(rect.height() / height as f32);
    let (w, h) = (width as f32 * scale, height as f32 * scale);
    Rect::from_size(rect.centre().x - f32::midpoint(w, 0.0), rect.centre().y - f32::midpoint(h, 0.0), w, h)
}

pub trait ArtAtlas {
    fn sprite(&self, handle: &str, size: ArtSize) -> Option<ArtId>;

    fn shown(&self, handle: &str) -> bool {
        self.sprite(handle, [1, 1]).is_some_and(|sprite| !self.placeholder(sprite))
    }

    fn revision(&self) -> u64 {
        0
    }

    fn placeholder(&self, sprite: ArtId) -> bool {
        let _ = sprite;
        false
    }

    fn look(&self, sprite: ArtId) -> Option<ArtLook> {
        let _ = sprite;
        None
    }
}

fn panel_luminance(cx: &Ctx<'_>) -> f32 {
    let panel = cx.tokens.colour(ColourRole::GlassPanel).over(cx.tokens.colour(ColourRole::SurfaceCanvas));
    scene_style::relative_luminance(panel.srgb)
}

pub const ART_UNSHOWN: &str = "picture not available";

pub fn unshown(art: &Art, cx: &Ctx<'_>) -> Option<Arc<str>> {
    if let Some(why) = art.why_missing() {
        return Some(format!("{} ({why})", art.short).into());
    }
    (!cx.art.shown(&art.handle)).then(|| art.short.clone())
}

pub fn missing(art: &Art, cx: &Ctx<'_>) -> bool {
    art.why_missing().is_some() || cx.art.sprite(&art.handle, [1, 1]).is_some_and(|sprite| cx.art.placeholder(sprite))
}

pub fn pixels(rect: Rect) -> ArtSize {
    [rect.width().round().max(1.0) as u32, rect.height().round().max(1.0) as u32]
}

pub fn snapped(rect: Rect) -> Rect {
    let [width, height] = pixels(rect);
    Rect::from_size(rect.x0.round(), rect.y0.round(), width as f32, height as f32)
}

pub struct NoArt;

impl ArtAtlas for NoArt {
    fn sprite(&self, _: &str, _: ArtSize) -> Option<ArtId> {
        None
    }
}

pub fn art<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, radius: f32, cx: &Ctx<'_>) {
    let edge = cx.hairline();
    let size = pixels(rect);
    let rect = snapped(rect);
    let sprite = cx.art.sprite(&art.handle, size).filter(|_| art.why_missing().is_none());
    match sprite.filter(|&sprite| !cx.art.placeholder(sprite)) {
        Some(sprite) => match cx.art.look(sprite) {
            Some(look) => {
                let fitted = contained(rect, look.size);
                let lifted = lift(look.luminance, panel_luminance(cx), scene_style::mark_floor()).unwrap_or(0.0);
                let radius = radius.min(f32::midpoint(fitted.height(), 0.0));
                out.b.art_lifted(key, fitted, sprite, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX), lifted);
                if look.opaque {
                    out.b.rect(key.child("edge"), fitted, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(edge, cx.ink(cx.styles.frame.art_edge)));
                }
            }
            None => {
                out.b.art(key, rect, sprite, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
                out.b.rect(key.child("edge"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(edge, cx.ink(cx.styles.frame.art_edge)));
            }
        },
        None if sprite.is_none() && art.why_missing().is_none() => out.want_art(&art.handle, size),
        None => not_recorded(out, key, rect, cx),
    }
}

pub fn fitted(rect: Rect, art: &Art, cx: &Ctx<'_>) -> Option<Rect> {
    let sprite = cx.art.sprite(&art.handle, pixels(rect)).filter(|&sprite| art.why_missing().is_none() && !cx.art.placeholder(sprite))?;
    let rect = snapped(rect);
    Some(cx.art.look(sprite).map_or(rect, |look| snapped(contained(rect, look.size))))
}

pub fn emblem<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, cx: &Ctx<'_>) {
    let size = pixels(rect);
    let sprite = cx.art.sprite(&art.handle, size).filter(|_| art.why_missing().is_none());
    match sprite.filter(|&sprite| !cx.art.placeholder(sprite)) {
        Some(sprite) => {
            let fitted = fitted(rect, art, cx).unwrap_or_else(|| snapped(rect));
            out.b.art(key, fitted, sprite, 0.0, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
        }
        None if sprite.is_none() && art.why_missing().is_none() => out.want_art(&art.handle, size),
        None => not_recorded(out, key, snapped(rect), cx),
    }
}

pub fn not_recorded<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, cx: &Ctx<'_>) {
    let dash = cx.shape(crate::missing::DASH, TypeRole::Micro, Some(rect.width()));
    let x = (rect.centre().x - f32::midpoint(dash.width, 0.0)).round();
    out.b.text(key.child("missing"), Point::new(x, baseline(rect.y0, rect.height(), &dash)), &dash, cx.ink(ColourRole::Missing));
}

#[cfg(test)]
mod tests {
    use scene_marks::Rect;

    use super::{contained, lift, luminance_of};

    fn contrast(a: f32, b: f32) -> f32 {
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn lifted(art: f32, k: f32) -> f32 {
        let encoded = ((art.powf(1.0 / 2.4) * 1.055 - 0.055).max(0.0) * k).min(1.0);
        ((encoded + 0.055) / 1.055).powf(2.4)
    }

    #[test]
    fn art_too_faint_for_its_panel_is_lifted_just_enough_in_either_theme_and_legible_art_is_left_alone() {
        let (dark, light) = (0.012, 0.92);
        assert_eq!(lift(0.5, dark, 3.0), None, "art already legible on a dark panel is drawn as it is");
        let k = lift(0.02, dark, 3.0).expect("dark art on a dark panel is lifted");
        assert!(k > 1.0 && contrast(lifted(0.02, k), dark) >= 2.9, "lifted to about the floor: {k}");
        let k = lift(0.85, light, 3.0).expect("pale art on a light panel is darkened");
        assert!(k < 1.0 && contrast(lifted(0.85, k), light) >= 2.9, "lowered to about the floor: {k}");
        assert_eq!(luminance_of(&[0, 0, 0, 0, 255, 255, 255, 255]), Some(1.0), "transparent pixels are not measured");
        assert_eq!(luminance_of(&[9, 9, 9, 0]), None);
    }

    #[test]
    fn art_keeps_its_true_shape_inside_its_box() {
        let fitted = contained(Rect::new(0.0, 0.0, 40.0, 20.0), [64, 64]);
        assert_eq!((fitted.width(), fitted.height(), fitted.x0), (20.0, 20.0, 10.0), "a square icon is centred, never stretched");
        let wide = contained(Rect::new(0.0, 0.0, 40.0, 20.0), [120, 30]);
        assert_eq!((wide.width(), wide.height()), (40.0, 10.0));
    }
}
