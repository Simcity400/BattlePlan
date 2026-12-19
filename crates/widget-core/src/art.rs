use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Color, Key, Rect, RectStyle};

use crate::ctx::Ctx;
use crate::out::Out;

pub use widget_data::art::*;

pub fn unshown(art: &Art, cx: &Ctx<'_>) -> Option<Arc<str>> {
    if let Some(why) = art.why_missing() {
        return Some(format!("{} ({why})", art.short).into());
    }
    (!cx.art.shown(&art.handle)).then(|| art.short.clone())
}

pub fn missing(art: &Art, cx: &Ctx<'_>) -> bool {
    art.why_missing().is_some() || cx.art.sprite(&art.handle, [1, 1]).is_some_and(|sprite| cx.art.placeholder(sprite))
}

fn look<'a>(cx: &Ctx<'a>) -> crate::flag::Look<'a> {
    crate::flag::Look { tokens: cx.tokens, styles: cx.styles, atlas: cx.art }
}

fn wanted<T: Hash + Clone>(out: &mut Out<T>, wanted: crate::flag::Wanted) {
    if let Some((handle, size)) = wanted {
        out.want_art(&handle, size);
    }
}

pub fn art<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, radius: f32, cx: &Ctx<'_>) {
    let shown = crate::flag::art_in(&mut out.b, &look(cx), key, rect, art, radius, crate::flag::Tone::FULL);
    wanted(out, shown);
}

pub fn art_toned<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, radius: f32, tone: crate::flag::Tone, cx: &Ctx<'_>) {
    let shown = crate::flag::art_in(&mut out.b, &look(cx), key, rect, art, radius, tone);
    wanted(out, shown);
}

/// Fit visible pixels into the icon slot. Callers choose the fallback for unavailable art.
pub fn trimmed_icon<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, opacity: f32, cx: &Ctx<'_>) -> bool {
    // The loader scales the entire sprite, including transparent margins. Sample
    // at twice the slot resolution so trimming doesn't magnify a tiny thumbnail.
    let size = pixels(rect).map(|edge| edge.saturating_add(edge));
    let sprite = cx.art.sprite(&art.handle, size).filter(|_| art.why_missing().is_none());
    match sprite.filter(|&sprite| !cx.art.placeholder(sprite)) {
        Some(sprite) => {
            let white = Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX).with_alpha(opacity);
            match cx.art.look(sprite) {
                Some(seen) => {
                    let lifted = lift(seen.luminance, crate::flag::panel_luminance(cx.tokens), scene_style::mark_floor()).unwrap_or(0.0);
                    let fitted = trimmed(snapped(rect), &seen);
                    out.b.art_lifted(key, fitted, sprite, 0.0, white, lifted);
                    let [width, height] = pixels(fitted);
                    if seen.size[0] < width || seen.size[1] < height {
                        out.want_art(&art.handle, size);
                    }
                }
                None => out.b.art(key, snapped(rect), sprite, 0.0, white),
            }
        }
        None if sprite.is_none() && art.why_missing().is_none() => out.want_art(&art.handle, size),
        None => return false,
    }
    true
}

pub fn flag<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, cx: &Ctx<'_>) {
    let shown = crate::flag::flag(&mut out.b, &look(cx), key, rect, art);
    wanted(out, shown);
}

pub fn flag_alone<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, cx: &Ctx<'_>) {
    art_alone(out, key, rect, art, flag_radius(cx), cx);
}

pub fn art_alone<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, radius: f32, cx: &Ctx<'_>) {
    self::art(out, key, rect, art, radius, cx);
    if !art.short.is_empty() && missing(art, cx) {
        crate::frame::tag(key.child("tag"), rect, &art.short, cx, out);
    }
}

pub fn plate_inset(rect: Rect, cx: &Ctx<'_>) -> Rect {
    let pad = cx.styles.frame.art_plate_pad;
    Rect::new(rect.x0 + pad, rect.y0 + pad, rect.x1 - pad, rect.y1 - pad)
}

pub fn plated<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, cx: &Ctx<'_>) {
    let f = &cx.styles.frame;
    out.b.rect(key.child("plate"), rect, &RectStyle::fill(cx.ink(f.art_plate)).radius(f.art_plate_radius));
    art_alone(out, key, plate_inset(rect, cx), art, 0.0, cx);
}

pub fn flag_radius(cx: &Ctx<'_>) -> f32 {
    crate::flag::radius(&cx.styles.chrome)
}

pub fn fitted(rect: Rect, art: &Art, cx: &Ctx<'_>) -> Option<Rect> {
    let sprite = cx.art.sprite(&art.handle, pixels(rect)).filter(|&sprite| art.why_missing().is_none() && !cx.art.placeholder(sprite))?;
    let rect = snapped(rect);
    Some(cx.art.look(sprite).map_or(rect, |look| snapped(contained(rect, look.size))))
}

pub fn emblem<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, art: &Art, cx: &Ctx<'_>) {
    let shown = crate::flag::emblem(&mut out.b, &look(cx), key, rect, art);
    wanted(out, shown);
}

pub fn stand_in<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, cx: &Ctx<'_>) {
    crate::flag::not_recorded(&mut out.b, cx.tokens, cx.styles, key, rect, false);
}

pub fn not_recorded<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, cx: &Ctx<'_>) {
    crate::flag::not_recorded(&mut out.b, cx.tokens, cx.styles, key, rect, true);
}
