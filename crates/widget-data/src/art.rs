use std::sync::Arc;

use scene_marks::{ArtId, ArtSize, Rect};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Art {
    pub handle: Arc<str>,
    pub short: Arc<str>,
}

pub const MISSING_PREFIX: &str = "missing/1/";
pub const FLAG_PREFIX: &str = "flag-chain/1/";
pub const FLAG_NOT_RECORDED: &str = "Flag Not Recorded";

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

    pub fn is_flag(&self) -> bool {
        self.handle.contains(FLAG_PREFIX) || self.why_missing() == Some(FLAG_NOT_RECORDED)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArtLook {
    pub size: ArtSize,
    pub luminance: f32,
    pub opaque: bool,
    pub content: scene_style::ArtContent,
}

impl ArtLook {
    pub fn of(size: ArtSize, rgba: &[u8]) -> Option<Self> {
        let luminance = luminance_of(rgba)?;
        Some(Self { size, luminance, opaque: scene_style::art_opaque(rgba), content: scene_style::art_content(size, rgba) })
    }
}

pub fn trimmed(rect: Rect, look: &ArtLook) -> Rect {
    let [x0, y0, x1, y1] = look.content;
    let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    if cw == 0 || ch == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return contained(rect, look.size);
    }
    let scale = (rect.width() / cw as f32).min(rect.height() / ch as f32);
    let centre = rect.centre();
    let left = centre.x - (x0 as f32 + f32::midpoint(cw as f32, 0.0)) * scale;
    let top = centre.y - (y0 as f32 + f32::midpoint(ch as f32, 0.0)) * scale;
    Rect::from_size(left, top, look.size[0] as f32 * scale, look.size[1] as f32 * scale)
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

    fn invalidation_revision(&self) -> u64 {
        self.revision()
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

pub const ART_UNSHOWN: &str = "picture not available";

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

#[cfg(test)]
mod tests {
    use scene_marks::Rect;

    use super::{Art, FLAG_NOT_RECORDED, FLAG_PREFIX, contained, lift, luminance_of};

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
        let faint_line = [0, 0, 0, 0, 220, 220, 220, 90, 0, 0, 0, 0, 220, 220, 220, 60];
        assert!(luminance_of(&faint_line).is_some_and(|l| l > 0.6), "a faint line drawing, all of it under half opaque as a small game icon is once scaled down, is still measured by its lines");
        let look = super::ArtLook::of([4, 1], &faint_line).expect("a faint drawing has a look, so it is drawn at its own shape and never stretched and framed as unknown art");
        assert_eq!((look.size, look.opaque), ([4, 1], false));
    }

    #[test]
    fn a_countrys_flag_is_known_as_one_however_it_is_drawn() {
        let flag = Art::new(format!("{FLAG_PREFIX}GER_fascism/GER"), "GER");
        assert!(flag.is_flag());
        assert!(Art::new(format!("badge/1/{}", flag.handle), "GER").is_flag(), "a flag drawn as a badge is still a flag");
        assert!(Art::new(format!("alpha/1/400/{}", flag.handle), "GER").is_flag(), "a faded flag is still a flag");
        assert!(Art::missing("GER", FLAG_NOT_RECORDED).is_flag(), "a country whose flag was not recorded keeps its place as a flag");
        assert!(!Art::new("equipment/1/sprite/GFX_infantry", "INF").is_flag());
        assert!(!Art::missing("Portrait", "No single character is linked").is_flag());
    }

    #[test]
    fn art_keeps_its_true_shape_inside_its_box() {
        let fitted = contained(Rect::new(0.0, 0.0, 40.0, 20.0), [64, 64]);
        assert_eq!((fitted.width(), fitted.height(), fitted.x0), (20.0, 20.0, 10.0), "a square icon is centred, never stretched");
        let wide = contained(Rect::new(0.0, 0.0, 40.0, 20.0), [120, 30]);
        assert_eq!((wide.width(), wide.height()), (40.0, 10.0));
    }
}
