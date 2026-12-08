use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Color, Key, Rect, RectStyle};
use scene_style::ColourRole;

use crate::ctx::Ctx;
use crate::out::Out;

pub use widget_data::art::*;

fn panel_luminance(cx: &Ctx<'_>) -> f32 {
    let panel = cx.tokens.colour(ColourRole::GlassPanel).over(cx.tokens.colour(ColourRole::SurfaceCanvas));
    scene_style::relative_luminance(panel.srgb)
}

pub fn unshown(art: &Art, cx: &Ctx<'_>) -> Option<Arc<str>> {
    if let Some(why) = art.why_missing() {
        return Some(format!("{} ({why})", art.short).into());
    }
    (!cx.art.shown(&art.handle)).then(|| art.short.clone())
}

pub fn missing(art: &Art, cx: &Ctx<'_>) -> bool {
    art.why_missing().is_some() || cx.art.sprite(&art.handle, [1, 1]).is_some_and(|sprite| cx.art.placeholder(sprite))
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
    let rect = snapped(rect);
    let radius = cx.radius(scene_style::RadiusRole::Mark).min(f32::midpoint(rect.height(), 0.0));
    out.b.hatch(key.child("missing"), rect, &crate::paint::hatch(cx, radius));
    out.b.rect(key.child("missing edge"), rect, &crate::paint::outline_in(cx, cx.ink(ColourRole::Missing), radius));
}
