use scene_marks::{Key, Rect, SceneBuilder};
use scene_style::ChromeStyle;
use widget_core::icons::{Icon, draw_marks};

use crate::paint::{Live, Paint, faded, icon_face, icon_ink};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub hit: f32,
    pub glyph: f32,
}

pub fn shell(c: &ChromeStyle) -> Metrics {
    Metrics { hit: c.line_zoom_button_size, glyph: c.line_zoom_glyph_size }
}

pub fn side(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, glyph: f32, icon: Icon, live: Live) {
    let round = f32::midpoint(rect.height().min(rect.width()), 0.0);
    icon_face(b, p, key, rect, round, false, live);
    let glyph = rect.height().min(rect.width()).min(glyph);
    let ink = p.ink(icon_ink(p.c, false, live));
    let ink = if live.held { faded(ink, p.c.disabled_opacity) } else { ink };
    draw_marks(b, key.child("glyph"), rect.centred(glyph, glyph), icon, ink);
}
