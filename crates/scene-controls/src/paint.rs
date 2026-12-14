use scene_marks::{Color, Key, Rect, RectStyle, SceneBuilder, Shadow};
use scene_style::{ChromeStyle, Colour, ColourRole, ElevationRole, FloatingSurface, ShadowLayer, Tokens, relative_luminance};

use crate::Kind;
use crate::state::Toggle;

#[derive(Clone, Copy)]
pub struct Paint<'a> {
    pub c: &'a ChromeStyle,
    pub tokens: &'a Tokens,
    pub scale: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub hovered: bool,
    pub pressed: bool,
    pub ring: bool,
    pub held: bool,
}

impl Live {
    fn active(self) -> bool {
        !self.held && (self.hovered || self.ring)
    }

    fn feedback(self, c: &ChromeStyle) -> f32 {
        if self.held {
            0.0
        } else if self.pressed {
            c.button_press_opacity
        } else if self.hovered {
            c.button_hover_opacity
        } else {
            0.0
        }
    }
}

pub fn canvas(tokens: &Tokens) -> scene_style::Colour {
    tokens.colour(ColourRole::SurfaceCanvas)
}

pub fn roles_drawing(tokens: &Tokens, inks: [u32; 2]) -> Vec<ColourRole> {
    let mut out = Vec::new();
    for ink in inks.into_iter().filter(|ink| Color(*ink).a() > 0) {
        for role in ColourRole::ALL {
            if Color::from(tokens.colour(role)).0 == ink && !out.contains(&role) {
                out.push(role);
            }
        }
    }
    out
}

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(f32::from(color.a()) / f32::from(u8::MAX) * opacity)
}

impl Paint<'_> {
    pub fn ink(&self, role: ColourRole) -> Color {
        faded(self.tokens.colour(role).into(), self.opacity)
    }

    fn held(self, live: Live) -> Self {
        if live.held { Self { opacity: self.opacity * self.c.disabled_opacity, ..self } } else { self }
    }

    fn chip(&self) -> f32 {
        self.tokens.radius.get(self.c.chip_radius)
    }

    fn line(&self) -> f32 {
        self.c.control_stroke * self.scale
    }

    fn shadow(&self, b: &mut SceneBuilder, key: Key, rect: Rect, radius: f32) {
        let layer = control_shadow(self.tokens);
        b.shadow(key.child("shadow"), rect, radius, &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: faded(layer.colour.into(), self.opacity) });
    }
}

pub fn control_shadow(tokens: &Tokens) -> ShadowLayer {
    tokens.lens.face(scene_style::LensFaceRole::Plain).shadow[0]
}

pub fn floating_surface(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, surface: FloatingSurface, radius: f32, elevation: Option<ElevationRole>) {
    let mut material = p.tokens.floating_material(surface);
    material.radius = radius;
    material.edge = p.tokens.colour(p.c.overlay_edge);
    material.highlight = p.tokens.colour(p.c.overlay_highlight);
    if let Some(role) = elevation {
        material.shadow = p.tokens.elevation.get(role);
    }
    if p.opacity < 1.0 {
        let toward = |from: f32, to: f32| to + (from - to) * p.opacity;
        material.tint.alpha *= p.opacity;
        material.flat_tint.alpha *= p.opacity;
        material.edge.alpha *= p.opacity;
        material.highlight.alpha *= p.opacity;
        material.blur *= p.opacity;
        material.saturation = toward(material.saturation, 1.0);
        material.window = [toward(material.window[0], 0.0), toward(material.window[1], 1.0)];
        material.grain *= p.opacity;
        material.rim *= p.opacity;
        for layer in &mut material.shadow {
            layer.colour.alpha *= p.opacity;
        }
    }
    b.glass_surface(key, rect, &material);
}

fn solid(tokens: &Tokens, fill: ColourRole, ink: ColourRole, amount: f32) -> Colour {
    let base = tokens.colour(fill);
    if amount == 0.0 {
        return base;
    }
    let light_ink = relative_luminance(tokens.colour(ink).srgb) > relative_luminance(base.srgb);
    let shade = if light_ink { ColourRole::FillShade } else { ColourRole::FillTint };
    tokens.colour(shade).with_alpha(amount).over(base)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingBand {
    pub rect: Rect,
    pub radius: f32,
    pub width: f32,
    pub colour: ColourRole,
}

pub fn ring_bands(tokens: &Tokens, rect: Rect, radius: f32, scale: f32, inset: bool) -> [RingBand; 2] {
    let f = &tokens.focus_ring;
    let width = f.width * scale;
    let outer = if inset { 0.0 } else { f.offset * scale + width };
    let inner = outer - width;
    let grown = |by: f32| Rect::new(rect.x0 - by, rect.y0 - by, rect.x1 + by, rect.y1 + by);
    [
        RingBand { rect: grown(inner), radius: (radius + inner).max(0.0), width: f.gap * scale, colour: f.gap_colour },
        RingBand { rect: grown(outer), radius: (radius + outer).max(0.0), width, colour: f.colour },
    ]
}

pub fn ring(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, radius: f32, inset: bool) {
    for (n, band) in ring_bands(p.tokens, rect, radius, 1.0, inset).into_iter().enumerate() {
        b.rect(key.child(("focus", n)), band.rect, &RectStyle::fill(Color::TRANSPARENT).radius(band.radius).stroke(band.width, p.ink(band.colour)));
    }
}

pub fn switch_fill(c: &ChromeStyle, tokens: &Tokens, value: Toggle, live: Live) -> Colour {
    if value == Toggle::On {
        return solid(tokens, c.switch_on_band, c.primary_ink, live.feedback(c));
    }
    let base = tokens.colour(c.switch_band);
    if live.active() { tokens.colour(c.row_hover_band).over(base) } else { base }
}

pub fn switch_knob(c: &ChromeStyle, tokens: &Tokens, value: Toggle) -> ColourRole {
    match value {
        Toggle::On => c.primary_ink,
        _ if tokens.mode == scene_style::Mode::Dark => c.quiet_ink,
        _ => c.switch_knob_tint,
    }
}

pub fn switch(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, value: Toggle, live: Live) {
    let c = p.c;
    let shown = p.held(live);
    let round = f32::midpoint(rect.height(), 0.0);
    let fill = switch_fill(c, p.tokens, value, live);
    let style = RectStyle::fill(faded(fill.into(), shown.opacity)).radius(round);
    let style = if value == Toggle::On { style } else { style.stroke(p.line(), shown.ink(c.switch_line)) };
    b.rect(key, rect, &style);
    let knob = f32::midpoint(c.switch_knob_size, 0.0) * p.scale;
    let inset = c.switch_knob_inset * p.scale;
    let x = match value {
        Toggle::On => rect.x1 - inset - knob,
        Toggle::Off => rect.x0 + inset + knob,
        Toggle::Unknown => f32::midpoint(rect.x0, rect.x1),
    };
    let y = f32::midpoint(rect.y0, rect.y1);
    let face = Rect::new(x - knob, y - knob, x + knob, y + knob);
    if !live.held {
        p.shadow(b, key, face, knob);
    }
    b.rect(key.child("knob"), face, &RectStyle::fill(shown.ink(switch_knob(c, p.tokens, value))).radius(knob));
    if live.ring {
        ring(b, p, key, rect, round, false);
    }
}

pub fn slider(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, at: f32, live: Live) {
    let c = p.c;
    let shown = p.held(live);
    let thumb = f32::midpoint(c.slider_thumb_size * p.scale, 0.0);
    let x = rect.x0 + thumb + (rect.width() - thumb - thumb) * at.clamp(0.0, 1.0);
    let y = f32::midpoint(rect.y0, rect.y1);
    let track = f32::midpoint(c.slider_track_height * p.scale, 0.0);
    let fill = if live.held { c.quiet_ink } else { c.switch_on_band };
    b.rect(key.child("track"), Rect::new(rect.x0, y - track, rect.x1, y + track), &RectStyle::fill(shown.ink(c.tab_track_band)).radius(track));
    b.rect(key.child("fill"), Rect::new(rect.x0, y - track, x, y + track), &RectStyle::fill(shown.ink(fill)).radius(track));
    let face = Rect::new(x - thumb, y - thumb, x + thumb, y + thumb);
    if !live.held && !live.pressed {
        p.shadow(b, key, face, thumb);
    }
    let edge = if live.active() || live.pressed { c.focus_line } else { c.control_line };
    let width = if live.pressed { c.focus_stroke * p.scale } else { p.line() };
    b.rect(key.child("thumb"), face, &RectStyle::fill(shown.ink(c.switch_knob_tint)).radius(thumb).stroke(width, shown.ink(edge)));
    if live.ring {
        ring(b, p, key, rect, f32::midpoint(rect.height(), 0.0), false);
    }
}

pub fn segment_ink(c: &ChromeStyle, selected: bool, live: Live) -> ColourRole {
    if selected || live.active() { c.tab_selected_ink } else { c.tab_ink }
}

pub fn segment(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, selected: bool, live: Live) {
    let c = p.c;
    let fill = if selected {
        if !live.held {
            p.shadow(b, key, rect, p.chip());
        }
        Some(c.tab_selected_band)
    } else if live.active() {
        Some(c.row_hover_band)
    } else {
        None
    };
    if let Some(fill) = fill {
        b.rect(key, rect, &RectStyle::fill(p.held(live).ink(fill)).radius(p.chip()));
    }
    if live.ring {
        ring(b, p, key, rect, p.chip(), false);
    }
}

pub fn track(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect) {
    b.rect(key, rect, &RectStyle::fill(p.ink(p.c.tab_track_band)).radius(p.tokens.radius.get(p.c.control_radius)));
}

pub fn tab(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, selected: bool, live: Live) {
    let c = p.c;
    if !selected && !live.active() {
        b.rect(key, rect, &RectStyle::fill(p.ink(c.tab_track_band)).radius(p.chip()));
    } else {
        segment(b, p, key, rect, selected, live);
    }
}

pub fn button_ink(c: &ChromeStyle, kind: Kind, live: Live) -> ColourRole {
    if kind == Kind::Quiet && live.active() { c.button_ink } else { crate::ink(c, kind) }
}

pub fn button_fill(c: &ChromeStyle, tokens: &Tokens, kind: Kind, live: Live) -> Option<Colour> {
    let role = match kind {
        Kind::Primary => return Some(solid(tokens, c.primary_band, c.primary_ink, live.feedback(c))),
        Kind::Danger => {
            let fill = tokens.colour(c.danger_band);
            return Some(fill.with_alpha(fill.alpha * (c.danger_opacity + live.feedback(c)).min(1.0)));
        }
        _ if live.pressed && !live.held => c.button_press_band,
        _ if live.active() => c.button_hover_band,
        Kind::Quiet | Kind::Link => return None,
        Kind::Secondary => c.button_band,
    };
    Some(tokens.colour(role))
}

pub fn button(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, kind: Kind, live: Live) {
    button_face(b, p, key, rect, p.tokens.radius.get(p.c.control_radius), kind, live);
}

pub fn button_face(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, radius: f32, kind: Kind, live: Live) {
    let c = p.c;
    let shown = p.held(live);
    if let Some(fill) = button_fill(c, p.tokens, kind, live) {
        if matches!(kind, Kind::Primary | Kind::Secondary) && !live.held && !live.pressed {
            p.shadow(b, key, rect, radius);
        }
        let style = RectStyle::fill(faded(fill.into(), shown.opacity)).radius(radius);
        let style = if kind == Kind::Secondary { style.stroke(p.line(), shown.ink(c.control_line)) } else { style };
        b.rect(key, rect, &style);
    }
    if live.ring {
        ring(b, p, key, rect, radius, false);
    }
}

pub fn icon_button(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, danger: bool, live: Live) {
    icon_face(b, p, key, rect, p.chip(), danger, live);
}

pub fn icon_face(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, radius: f32, danger: bool, live: Live) {
    let c = p.c;
    if live.active() || (live.pressed && !live.held) {
        let style = if danger {
            RectStyle::fill(faded(p.ink(c.danger_band), c.danger_opacity))
        } else {
            RectStyle::fill(p.ink(if live.pressed { c.button_press_band } else { c.row_hover_band }))
        };
        b.rect(key, rect, &style.radius(radius));
    }
    if live.ring {
        ring(b, p, key, rect, radius, false);
    }
}

pub fn icon_ink(c: &ChromeStyle, danger: bool, live: Live) -> ColourRole {
    match (danger, live.active()) {
        (true, true) => c.negative_ink,
        (false, true) => c.overlay_ink,
        _ => c.overlay_quiet_ink,
    }
}

pub fn row(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, selected: bool, danger: bool, live: Live) {
    let c = p.c;
    let gap = f32::midpoint(0.0, c.menu_item_gap * p.scale);
    let band = Rect::new(rect.x0, rect.y0 + gap, rect.x1, rect.y1 - gap);
    let radius = p.tokens.radius.get(c.control_radius);
    let fill = match (live.active(), danger, selected) {
        (true, true, _) => Some(faded(p.ink(c.danger_band), c.danger_opacity)),
        (true, false, _) => Some(p.ink(c.row_hover_band)),
        (false, _, true) => Some(p.ink(c.row_selected_band)),
        _ => None,
    };
    if let Some(fill) = fill {
        b.rect(key, band, &RectStyle::fill(fill).radius(radius));
    }
    if live.ring && !live.held {
        ring(b, p, key, band, radius, true);
    }
}

pub fn field(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, refused: bool, focused: bool, hovered: bool) {
    let c = p.c;
    let (width, line) = match (refused, focused) {
        (true, _) => (c.focus_stroke, c.negative_ink),
        (false, true) => (c.focus_stroke, c.focus_line),
        (false, false) => (c.control_stroke, c.control_line),
    };
    let band = if hovered && !focused { c.button_hover_band } else { c.button_band };
    b.rect(key, rect, &RectStyle::fill(p.ink(band)).radius(p.tokens.radius.get(c.control_radius)).stroke(width * p.scale, p.ink(line)));
}

pub fn search(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, holding: bool, live: Live) {
    let c = p.c;
    let radius = p.tokens.radius.get(c.control_radius);
    if holding {
        let halo = c.catalogue_search_halo * p.scale;
        b.rect(key.child("halo"), Rect::new(rect.x0 - halo, rect.y0 - halo, rect.x1 + halo, rect.y1 + halo), &RectStyle::fill(p.ink(c.placeholder_band)).radius(radius + halo));
        b.rect(key, rect, &RectStyle::fill(p.ink(c.overlay_plate)).radius(radius).stroke(p.line(), p.ink(c.guide_line)));
    } else if live.active() || live.pressed {
        b.rect(key, rect, &RectStyle::fill(p.ink(c.row_hover_band)).radius(radius));
    }
    if live.ring && !holding {
        ring(b, p, key, rect, radius, true);
    }
}

pub fn nav(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, current: bool, live: Live) {
    let c = p.c;
    let fill = if current {
        Some(c.shell_press_ground)
    } else if live.active() || live.pressed {
        Some(c.shell_hover_ground)
    } else {
        None
    };
    if let Some(role) = fill {
        b.rect(key, rect, &RectStyle::fill(p.ink(role)).radius(p.chip()));
    }
    if live.ring {
        ring(b, p, key, rect, p.chip(), true);
    }
}

pub fn nav_item(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, current: bool, live: Live) {
    let c = p.c;
    let radius = c.nav_item_radius;
    let fill = if current {
        Some(c.shell_tint_band)
    } else if live.active() || live.pressed {
        Some(c.side_hover_band)
    } else {
        None
    };
    if let Some(role) = fill {
        b.rect(key, rect, &RectStyle::fill(p.ink(role)).radius(radius));
    }
    if live.ring {
        ring(b, p, key, rect, radius, true);
    }
}

pub fn swatch(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, colour: Option<Color>, radius: f32, live: Live) {
    let c = p.c;
    let rim = p.line();
    let edge = if live.hovered { c.overlay_quiet_ink } else { c.control_line };
    b.rect(key, rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(rim, p.ink(edge)));
    let inner = rect.inset(rim + rim);
    let inner_radius = (radius - rim - rim).max(0.0);
    match colour {
        Some(colour) => {
            if colour.a() < u8::MAX {
                let (mx, my) = (f32::midpoint(inner.x0, inner.x1), f32::midpoint(inner.y0, inner.y1));
                b.rect(key.child("checker ground"), inner, &RectStyle::fill(p.ink(c.button_band)).radius(inner_radius));
                b.rect(key.child(("checker", 0)), Rect::new(mx, inner.y0, inner.x1, my), &RectStyle::fill(p.ink(c.divider_line)));
                b.rect(key.child(("checker", 1)), Rect::new(inner.x0, my, mx, inner.y1), &RectStyle::fill(p.ink(c.divider_line)));
            }
            b.rect(key.child("sample"), inner, &RectStyle::fill(faded(colour, p.opacity)).radius(inner_radius));
        }
        None => b.hatch(key.child("missing"), inner, &scene_marks::Hatch { pitch: c.picker_hatch_pitch * p.scale, width: c.picker_hatch_stroke * p.scale, radius: inner_radius, line: p.ink(ColourRole::MissingHatch), ground: p.ink(ColourRole::MissingFill) }),
    }
    if live.ring {
        ring(b, p, key, rect, radius, false);
    }
}

pub fn samples(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, colours: &[Color], radius: f32) {
    let rim = p.line();
    b.rect(key, rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(rim, p.ink(p.c.divider_line)));
    let inner = rect.inset(rim);
    let width = inner.width() / colours.len().max(1) as f32;
    for (at, colour) in colours.iter().enumerate() {
        let x0 = inner.x0 + width * at as f32;
        b.rect(key.child(("sample", at)), Rect::new(x0, inner.y0, x0 + width, inner.y1), &RectStyle::fill(faded(*colour, p.opacity)));
    }
}

pub fn keycap_face(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, lit: bool) {
    let c = p.c;
    let corner = p.tokens.radius.get(scene_style::RadiusRole::Mark);
    let line = p.line();
    let fill = if lit { c.button_hover_band } else { c.button_band };
    b.rect(key, rect, &RectStyle::fill(p.ink(fill)).radius(corner).stroke(line, p.ink(c.control_line)));
    let inset = corner.min(f32::midpoint(rect.width(), 0.0));
    b.rect(key.child("lip"), Rect::new(rect.x0 + inset, rect.y1 - line - line, rect.x1 - inset, rect.y1 - line), &RectStyle::fill(p.ink(c.control_line)));
}

pub fn keycap_group(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, live: Live) {
    if live.ring {
        ring(b, p, key, rect, p.chip(), false);
    }
}

pub fn keycap_field(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: Rect, refused: bool) {
    let c = p.c;
    let line = if refused { c.negative_ink } else { c.focus_line };
    b.rect(key, rect, &RectStyle::fill(p.ink(c.button_band)).radius(p.chip()).stroke(c.focus_stroke * p.scale, p.ink(line)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(paint: impl FnOnce(&mut SceneBuilder, &Paint<'_>)) -> String {
        let scale = scene_style::Scale::ONE;
        let tokens = Tokens::resolve(scene_style::Theme::dark(), scale);
        let c = scene_style::FamilyStyles::at(scale).chrome;
        let p = Paint { c: &c, tokens: &tokens, scale: 1.0, opacity: 1.0 };
        let mut b = SceneBuilder::new();
        paint(&mut b, &p);
        format!("{:?}", b.finish())
    }

    #[test]
    fn a_switch_that_is_on_and_a_field_show_the_hover_every_actionable_control_shows() {
        let rect = Rect::new(0.0, 0.0, 40.0, 22.0);
        let hovered = Live { hovered: true, ..Live::default() };
        for value in [Toggle::On, Toggle::Off] {
            let rest = drawn(|b, p| switch(b, p, Key::of("switch"), rect, value, Live::default()));
            assert_ne!(rest, drawn(|b, p| switch(b, p, Key::of("switch"), rect, value, hovered)), "{value:?}: a hovered switch looks hovered");
            let held = drawn(|b, p| switch(b, p, Key::of("switch"), rect, value, Live { held: true, ..Live::default() }));
            assert_eq!(held, drawn(|b, p| switch(b, p, Key::of("switch"), rect, value, Live { held: true, ..hovered })), "{value:?}: a held one does not answer the pointer");
        }
        let field = |hovered| drawn(|b, p| super::field(b, p, Key::of("field"), rect, false, false, hovered));
        assert_ne!(field(false), field(true), "a hovered field looks hovered");
    }
}
