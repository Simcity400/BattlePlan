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
        Some(sprite) => {
            match atlas.look(sprite) {
                Some(seen) => {
                    let fitted = contained(rect, seen.size);
                    let lifted = lift(seen.luminance, panel_luminance(tokens), scene_style::mark_floor()).unwrap_or(0.0);
                    let radius = radius.min(f32::midpoint(fitted.height(), 0.0));
                    b.art_toned(key, fitted, sprite, radius, white, lifted, tone.grey);
                    if seen.opaque {
                        b.rect(key.child("edge"), fitted, &edged.radius(radius));
                    }
                }
                None => {
                    b.art_toned(key, rect, sprite, radius, white, 0.0, tone.grey);
                    b.rect(key.child("edge"), rect, &edged.radius(radius));
                }
            }
            None
        }
        None if sprite.is_none() && art.why_missing().is_none() => Some((Arc::clone(&art.handle), size)),
        None if art.why_missing().is_none() => {
            stand_in(b, tokens, styles, key, rect);
            None
        }
        None => {
            not_recorded(b, tokens, styles, key, rect);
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
        None if art.why_missing().is_none() => {
            stand_in(b, tokens, styles, key, snapped(rect));
            None
        }
        None => {
            not_recorded(b, tokens, styles, key, snapped(rect));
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

pub fn stand_in(b: &mut SceneBuilder, tokens: &Tokens, styles: &FamilyStyles, key: Key, rect: Rect) {
    let rect = snapped(rect);
    let shown = placeholder(tokens, &styles.frame, &styles.missing, rect.height());
    b.rect(key.child("stand-in"), rect, &RectStyle::fill(shown.hatch.ground).radius(shown.hatch.radius).stroke(shown.edge_width, shown.edge));
}

pub fn not_recorded(b: &mut SceneBuilder, tokens: &Tokens, styles: &FamilyStyles, key: Key, rect: Rect) {
    let rect = snapped(rect);
    let shown = placeholder(tokens, &styles.frame, &styles.missing, rect.height());
    b.hatch(key.child("missing"), rect, &shown.hatch);
    b.rect(key.child("missing edge"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(shown.hatch.radius).stroke(shown.edge_width, shown.edge));
}

#[cfg(test)]
mod tests {
    use scene_marks::{ArtId, ArtSize, Fades, Key, Rect, Scene, SceneBuilder};
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
    use widget_data::art::{Art, ArtAtlas};

    struct Failed;

    impl ArtAtlas for Failed {
        fn sprite(&self, _: &str, _: ArtSize) -> Option<ArtId> {
            Some(ArtId(1))
        }

        fn placeholder(&self, sprite: ArtId) -> bool {
            sprite == ArtId(1)
        }
    }

    #[test]
    fn art_that_failed_to_load_draws_one_stand_in_and_never_the_hatch_of_art_not_recorded() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let look = super::Look { tokens: &tokens, styles: &styles, atlas: &Failed };
        let drawn = |art: &Art| {
            let mut b = SceneBuilder::new();
            super::art_in(&mut b, &look, Key::of("flag"), Rect::new(0.0, 0.0, 24.0, 16.0), art, 2.0, super::Tone::FULL);
            let mut scene = Scene::new();
            scene.reconcile(b.finish(), Fades::NONE);
            (scene.painted_bounds(Key::of("flag").child("stand-in")).is_some(), scene.painted_bounds(Key::of("flag").child("missing")).is_some())
        };
        assert_eq!(drawn(&Art::new("flag:ZQA", "ZQA")), (true, false), "art the installation could not give draws the stand-in, not the hatch that means the recording lacks it");
        assert_eq!(drawn(&super::missing("ZQA")), (false, true), "art the recording does not hold keeps the hatch");
    }
}
