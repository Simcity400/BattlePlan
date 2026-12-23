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

    fn settled(&self, handle: &str, size: ArtSize) -> bool {
        self.sprite(handle, size).is_some()
    }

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
