use std::sync::Arc;

use scene_marks::{ArtSize, Color, Hatch, Key, Rect, RectStyle, SceneBuilder};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, FrameStyle, MissingStyle, RadiusRole, StrokeRole, Tokens};
use widget_data::art::{Art, ArtAtlas, contained, lift, pixels, snapped};

pub const NOT_RECORDED: &str = widget_data::art::FLAG_NOT_RECORDED;

pub type Wanted = Option<(Arc<str>, ArtSize)>;

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub tokens: &'a Tokens,
    pub styles: &'a FamilyStyles,
    pub atlas: &'a dyn ArtAtlas,
}

pub fn radius(c: &ChromeStyle) -> f32 {
    c.flag_radius
}

pub fn missing(what: &str) -> Art {
    Art::missing(what, NOT_RECORDED)
}

pub fn panel_luminance(tokens: &Tokens) -> f32 {
    let panel = tokens.colour(ColourRole::GlassPanel).over(tokens.colour(ColourRole::SurfaceCanvas));
    scene_style::relative_luminance(panel.srgb)
}

pub fn flag(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect, art: &Art) -> Wanted {
    art_in(b, look, key, rect, art, radius(&look.styles.chrome), Tone::FULL)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub grey: f32,
    pub opacity: f32,
}

impl Tone {
    pub const FULL: Tone = Tone { grey: 0.0, opacity: 1.0 };
}

pub fn art_in(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect, art: &Art, radius: f32, tone: Tone) -> Wanted {
    let Look { tokens, styles, atlas } = *look;
    let edge = tokens.stroke.get(StrokeRole::Hairline);
    let size = pixels(rect);
    let rect = snapped(rect);
    let sprite = atlas.sprite(&art.handle, size).filter(|_| art.why_missing().is_none());
    let white = Color::rgba(u8::MAX, u8::MAX, u8::MAX, (tone.opacity.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8);
    let edged = RectStyle::fill(Color::TRANSPARENT).stroke(edge, tokens.colour(styles.frame.art_edge).into());
    match sprite.filter(|&sprite| !atlas.placeholder(sprite)) {
        Some(sprite) => match atlas.look(sprite) {
            Some(seen) => {
                // A cached flag may have been resampled for a different widget's slot.
                let fitted = if art.is_flag() { rect } else { contained(rect, seen.size) };
                let panel = panel_luminance(tokens);
                let plate = (!seen.opaque && !scene_style::art_reaches(seen.luminance, panel, scene_style::mark_floor())).then(|| if seen.luminance < panel { ColourRole::FillInkLight } else { styles.frame.art_plate });
                let lifted = if plate.is_some() { 0.0 } else { lift(seen.luminance, panel, scene_style::mark_floor()).unwrap_or(0.0) };
                let radius = radius.min(f32::midpoint(fitted.height(), 0.0));
                if let Some(role) = plate {
                    b.rect(key.child("plate"), fitted, &RectStyle::fill(tokens.colour(role).into()).radius(radius.max(styles.frame.art_plate_radius.min(f32::midpoint(fitted.height(), 0.0)))));
                }
                b.art_toned(key, fitted, sprite, radius, white, lifted, tone.grey);
                if seen.opaque {
                    b.rect(key.child("edge"), fitted, &edged.radius(radius));
                }
                let [width, height] = pixels(fitted);
                (seen.size[0] < width || seen.size[1] < height).then(|| (Arc::clone(&art.handle), size))
            }
            None => {
                b.art_toned(key, rect, sprite, radius, white, 0.0, tone.grey);
                b.rect(key.child("edge"), rect, &edged.radius(radius));
                None
            }
        },
        None if sprite.is_none() && art.why_missing().is_none() => Some((Arc::clone(&art.handle), size)),
        None => {
            not_recorded(b, tokens, styles, key, rect, art.why_missing().is_some());
            None
        }
    }
}

pub fn emblem(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect, art: &Art) -> Wanted {
    let Look { tokens, styles, atlas } = *look;
    let size = pixels(rect);
    let sprite = atlas.sprite(&art.handle, size).filter(|_| art.why_missing().is_none());
    match sprite.filter(|&sprite| !atlas.placeholder(sprite)) {
        Some(sprite) => {
            let fitted = atlas.look(sprite).map_or_else(|| snapped(rect), |seen| snapped(contained(snapped(rect), seen.size)));
            b.art(key, fitted, sprite, 0.0, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
            None
        }
        None if sprite.is_none() && art.why_missing().is_none() => Some((Arc::clone(&art.handle), size)),
        None => {
            not_recorded(b, tokens, styles, key, snapped(rect), art.why_missing().is_some());
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placeholder {
    pub hatch: Hatch,
    pub edge: Color,
    pub edge_width: f32,
}

pub fn placeholder(tokens: &Tokens, frame: &FrameStyle, missing: &MissingStyle, height: f32) -> Placeholder {
    let radius = tokens.radius.get(RadiusRole::Mark).min(f32::midpoint(height, 0.0));
    let hatch = Hatch {
        pitch: frame.hatch_pitch,
        width: tokens.stroke.get(StrokeRole::Hatch),
        radius,
        line: tokens.colour(missing.hatch_line).into(),
        ground: tokens.colour(missing.hatch_ground).into(),
    };
    Placeholder { hatch, edge: tokens.colour(ColourRole::Missing).into(), edge_width: tokens.stroke.get(StrokeRole::Hairline) }
}

pub fn not_recorded(b: &mut SceneBuilder, tokens: &Tokens, styles: &FamilyStyles, key: Key, rect: Rect, recorded: bool) {
    let rect = snapped(rect);
    let shown = placeholder(tokens, &styles.frame, &styles.missing, rect.height());
    if recorded {
        b.hatch(key.child("missing"), rect, &shown.hatch);
    }
    let (edge, ground) = if recorded { ("missing edge", Color::TRANSPARENT) } else { ("stand-in", shown.hatch.ground) };
    b.rect(key.child(edge), rect, &RectStyle::fill(ground).radius(shown.hatch.radius).stroke(shown.edge_width, shown.edge));
}
