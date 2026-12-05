use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{ArtId, ArtSize, Color, Key, Point, Rect, RectStyle};
use scene_style::TypeRole;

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
}

pub const ART_UNSHOWN: &str = "picture not available";

pub fn unshown(art: &Art, cx: &Ctx<'_>) -> Option<Arc<str>> {
    if let Some(why) = art.why_missing() {
        return Some(format!("{} ({why})", art.short).into());
    }
    (!cx.art.shown(&art.handle)).then(|| art.short.clone())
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
    match cx.art.sprite(&art.handle, size).filter(|_| art.why_missing().is_none()) {
        Some(sprite) => {
            out.b.art(key, rect, sprite, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
        }
        None => {
            if art.why_missing().is_none() {
                out.want_art(&art.handle, size);
            }
            out.b.rect(key, rect, &RectStyle::fill(cx.ink(cx.styles.frame.art_band)).radius(radius));
            let label = cx.shape(&art.short, TypeRole::Micro, Some(rect.width()));
            if !label.truncated && label.width <= rect.width() {
                let x = (rect.centre().x - f32::midpoint(label.width, 0.0)).round();
                out.b.text(key.child("short"), Point::new(x, baseline(rect.y0, rect.height(), &label)), &label, cx.ink(cx.styles.frame.art_label_ink));
            }
        }
    }
    out.b.rect(key.child("edge"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(edge, cx.ink(cx.styles.frame.art_edge)));
}
