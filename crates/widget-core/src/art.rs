use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{ArtId, Color, Key, Point, Rect, RectStyle};
use scene_style::{ColourRole, TypeRole};

use crate::ctx::{Ctx, baseline};
use crate::out::Out;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Art {
    pub handle: Arc<str>,
    pub short: Arc<str>,
}

impl Art {
    pub fn new(handle: impl Into<Arc<str>>, short: impl Into<Arc<str>>) -> Self {
        Self { handle: handle.into(), short: short.into() }
    }
}

pub trait ArtAtlas {
    fn sprite(&self, handle: &str) -> Option<ArtId>;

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
    match cx.art.sprite(&art.handle) {
        Some(sprite) if !cx.art.placeholder(sprite) => None,
        _ => Some(art.short.clone()),
    }
}

pub struct NoArt;

impl ArtAtlas for NoArt {
    fn sprite(&self, _: &str) -> Option<ArtId> {
        None
    }
}

pub fn art<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, radius: f32, cx: &Ctx<'_>) {
    let edge = cx.hairline();
    match cx.art.sprite(&art.handle) {
        Some(sprite) => {
            out.b.art(key, rect, sprite, radius, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
        }
        None => {
            out.want_art(&art.handle);
            out.b.rect(key, rect, &RectStyle::fill(cx.ink(ColourRole::FillControlHover)).radius(radius));
            let label = cx.shape(&art.short, TypeRole::Micro, Some(rect.width()));
            if !label.truncated && label.width <= rect.width() {
                let x = (rect.centre().x - f32::midpoint(label.width, 0.0)).round();
                out.b.text(key.child("short"), Point::new(x, baseline(rect.y0, rect.height(), &label)), &label, cx.ink(ColourRole::TextSecondary));
            }
        }
    }
    out.b.rect(key.child("edge"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(edge, cx.ink(ColourRole::GlassEdge)));
}
