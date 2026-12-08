use std::sync::Arc;

use scene_marks::{ArtSize, Build, ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, Shadow};
use scene_style::{ChromeStyle, ColourRole, GlassSurface, RadiusRole, TypeRole};
use widget_core::Ctx;
use widget_core::out::Out;

use super::{Kind, Lines, Live, Look, Sheet};
use crate::components::Kind as ButtonKind;

pub struct Painter<'a> {
    pub cx: &'a Ctx<'a>,
    pub c: &'a ChromeStyle,
    pub s: f32,
}

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(f32::from(color.a()) / f32::from(u8::MAX) * opacity)
}

struct Sheeted<'p> {
    p: &'p Painter<'p>,
    opacity: f32,
    origin: (f32, f32),
    corner: Option<RadiusRole>,
    elevation: Option<scene_style::ElevationRole>,
}

impl Sheeted<'_> {
    fn r(&self, r: Rect) -> Rect {
        let s = self.p.s;
        Rect::new((r.x0 + self.origin.0) * s, (r.y0 + self.origin.1) * s, (r.x1 + self.origin.0) * s, (r.y1 + self.origin.1) * s)
    }

    fn ink(&self, role: ColourRole) -> Color {
        faded(self.p.cx.ink(role), self.opacity)
    }

    fn radius(&self, role: RadiusRole) -> f32 {
        self.p.cx.radius(role)
    }

    fn ring(&self, b: &mut SceneBuilder, key: Key, rect: Rect, radius: f32, inset: bool) {
        let c = self.p.c;
        let w = c.focus_stroke * self.p.s;
        let (rect, radius) = if inset { (rect, radius) } else { (Rect::new(rect.x0 - w, rect.y0 - w, rect.x1 + w, rect.y1 + w), radius + w) };
        b.rect(key.child("focus"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(w, self.ink(c.focus_line)));
    }

    fn plate(&self, b: &mut SceneBuilder, key: Key, rect: Rect) {
        let c = self.p.c;
        let tokens = self.p.cx.tokens;
        let mut material = tokens.material(GlassSurface::Overlay);
        let fade = |colour: scene_style::Colour| scene_style::Colour { alpha: colour.alpha * self.opacity, ..colour };
        material.tint = fade(tokens.colour(c.overlay_plate));
        material.flat_tint = material.tint;
        material.edge = match self.elevation {
            Some(_) => fade(tokens.colour(c.modal_edge_line).with_alpha(tokens.colour(c.modal_edge_line).alpha * c.modal_edge_opacity)),
            None => fade(tokens.colour(c.overlay_edge)),
        };
        material.highlight = fade(tokens.colour(c.overlay_highlight));
        material.radius = self.corner.map_or(0.0, |role| self.radius(role));
        if self.opacity < 1.0 {
            let toward = |from: f32, to: f32| to + (from - to) * self.opacity;
            material.blur *= self.opacity;
            material.saturation = toward(material.saturation, 1.0);
            material.window = [toward(material.window[0], 0.0), toward(material.window[1], 1.0)];
            material.grain *= self.opacity;
            material.rim *= self.opacity;
        }
        if let Some(role) = self.elevation {
            material.shadow = tokens.elevation.get(role);
        }
        for layer in &mut material.shadow {
            layer.colour = fade(layer.colour);
        }
        b.glass_surface(key, rect, &material);
    }

    fn hit(&self, b: &mut SceneBuilder, key: Key, rect: Rect, look: Look, live: Live) {
        let c = self.p.c;
        let chip = self.radius(c.chip_radius);
        let active = !live.dim && (live.hovered || live.focused || live.lit);
        let danger = |b: &mut SceneBuilder| b.rect(key, rect, &RectStyle::fill(faded(self.ink(c.danger_band), c.danger_opacity)).radius(chip));
        match look {
            Look::Row { checked, danger: red } => {
                let fill = match (active, red, checked) {
                    (true, true, _) => Some(faded(self.ink(c.danger_band), c.danger_opacity)),
                    (true, false, _) => Some(self.ink(c.row_hover_band)),
                    (false, _, true) => Some(self.ink(c.row_selected_band)),
                    _ => None,
                };
                if let Some(fill) = fill {
                    b.rect(key, rect, &RectStyle::fill(fill).radius(chip));
                }
                if live.focused && !live.dim {
                    self.ring(b, key, rect, chip, true);
                }
            }
            Look::Button(kind) => {
                let fill = match kind {
                    ButtonKind::Primary => Some(self.ink(c.primary_band)),
                    ButtonKind::Danger => {
                        danger(b);
                        None
                    }
                    _ if live.pressed => Some(self.ink(c.button_press_band)),
                    _ if live.hovered || live.focused => Some(self.ink(c.button_hover_band)),
                    ButtonKind::Quiet => None,
                    ButtonKind::Secondary => Some(self.ink(c.button_band)),
                };
                if let Some(fill) = fill {
                    let style = RectStyle::fill(fill).radius(chip);
                    let style = if kind == ButtonKind::Secondary { style.stroke(c.control_stroke * self.p.s, self.ink(c.control_line)) } else { style };
                    b.rect(key, rect, &style);
                }
                if live.focused {
                    self.ring(b, key, rect, chip, false);
                }
            }
            Look::Segment { selected } => {
                let fill = if selected {
                    Some(self.ink(c.tab_selected_band))
                } else if live.hovered {
                    Some(self.ink(c.row_hover_band))
                } else {
                    None
                };
                if let Some(fill) = fill {
                    b.rect(key, rect, &RectStyle::fill(fill).radius(chip));
                }
                if live.focused {
                    self.ring(b, key, rect, chip, false);
                }
            }
            Look::Ghost { danger: red } => {
                if active || live.pressed {
                    if red {
                        danger(b);
                    } else {
                        let fill = if live.pressed { c.button_press_band } else { c.row_hover_band };
                        b.rect(key, rect, &RectStyle::fill(self.ink(fill)).radius(chip));
                    }
                }
                if live.focused {
                    self.ring(b, key, rect, chip, false);
                }
            }
            Look::Field | Look::Refused => {
                let (width, line) = match look {
                    Look::Refused => (c.focus_stroke, c.negative_ink),
                    _ if live.focused || live.lit => (c.focus_stroke, c.focus_line),
                    _ => (c.control_stroke, c.control_line),
                };
                b.rect(key, rect, &RectStyle::fill(self.ink(c.button_band)).radius(chip).stroke(width * self.p.s, self.ink(line)));
            }
            Look::Cell { selected, ring, band, gap } => {
                let fill = if selected {
                    Some(self.ink(c.primary_band))
                } else if active {
                    Some(self.ink(c.row_hover_band))
                } else if band {
                    Some(self.ink(c.range_band))
                } else {
                    None
                };
                if let Some(fill) = fill {
                    b.rect(key, rect, &RectStyle::fill(fill).radius(if band && !selected && !active { 0.0 } else { chip }));
                }
                if gap && !selected {
                    let hatch = scene_marks::Hatch { pitch: c.picker_hatch_pitch * self.p.s, width: c.picker_hatch_stroke * self.p.s, radius: chip, line: self.ink(ColourRole::MissingHatch), ground: self.ink(ColourRole::MissingFill) };
                    b.hatch(key.child("gap"), rect, &hatch);
                }
                if ring && !selected {
                    b.rect(key.child("ring"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(chip).stroke(c.focus_stroke * self.p.s, self.ink(c.primary_band)));
                }
                if live.focused {
                    self.ring(b, key, rect, chip, false);
                }
            }
            Look::Slider => {
                if live.focused {
                    self.ring(b, key, rect, f32::midpoint(rect.height(), 0.0), false);
                }
            }
            Look::Card { selected } => {
                let radius = self.radius(c.control_radius);
                let s = self.p.s;
                let style = if selected {
                    RectStyle::fill(self.ink(c.placeholder_band)).stroke(c.catalogue_card_selected_stroke * s, self.ink(c.guide_line))
                } else {
                    let fill = if active || live.pressed { self.ink(c.row_hover_band) } else { Color::TRANSPARENT };
                    RectStyle::fill(fill).stroke(c.control_stroke * s, self.ink(c.control_line))
                };
                b.rect(key, rect, &style.radius(radius));
                if live.focused {
                    self.ring(b, key, rect, radius, false);
                }
            }
            Look::Tile { selected, filled } => {
                let radius = self.radius(c.overlay_radius);
                let s = self.p.s;
                let fill = if selected && filled {
                    c.row_selected_band
                } else if active || live.pressed {
                    c.row_hover_band
                } else {
                    c.button_band
                };
                let (line, width) = if selected { (c.focus_line, c.settings_selected_stroke) } else { (c.divider_line, c.control_stroke) };
                b.rect(key, rect, &RectStyle::fill(self.ink(fill)).radius(radius).stroke(width * s, self.ink(line)));
                if live.focused {
                    self.ring(b, key, rect, radius, false);
                }
            }
            Look::Search { holding } => {
                let radius = self.radius(c.control_radius);
                let s = self.p.s;
                if holding {
                    let halo = c.catalogue_search_halo * s;
                    b.rect(key.child("halo"), Rect::new(rect.x0 - halo, rect.y0 - halo, rect.x1 + halo, rect.y1 + halo), &RectStyle::fill(self.ink(c.placeholder_band)).radius(radius + halo));
                    b.rect(key, rect, &RectStyle::fill(self.ink(c.overlay_plate)).radius(radius).stroke(c.control_stroke * s, self.ink(c.guide_line)));
                } else if active || live.pressed {
                    b.rect(key, rect, &RectStyle::fill(self.ink(c.row_hover_band)).radius(radius));
                }
                if live.focused && !holding {
                    self.ring(b, key, rect, radius, true);
                }
            }
            Look::Nav { current } => {
                let fill = if current {
                    Some(c.shell_press_ground)
                } else if active || live.pressed {
                    Some(c.shell_hover_ground)
                } else {
                    None
                };
                if let Some(role) = fill {
                    b.rect(key, rect, &RectStyle::fill(self.ink(role)).radius(chip));
                }
                if live.focused {
                    self.ring(b, key, rect, chip, true);
                }
            }
            Look::Bare => {}
        }
    }

    fn wire(&self, b: &mut SceneBuilder, key: Key, rect: Rect, wire: &super::Wire) {
        let c = self.p.c;
        let s = self.p.s;
        let ink = |colour: Color| faded(colour, self.opacity);
        b.rect(key, rect, &RectStyle::fill(ink(wire.canvas)));
        let side = Rect::new(rect.x0, rect.y0, rect.x0 + rect.width() * c.settings_wire_side_ratio, rect.y1);
        b.rect(key.child("side"), side, &RectStyle::fill(ink(wire.side)));
        let stroke = c.control_stroke * s;
        b.rect(key.child("side line"), Rect::new(side.x1 - stroke, side.y0, side.x1, side.y1), &RectStyle::fill(ink(wire.line)));
        let inset = rect.width() * c.settings_wire_inset_ratio;
        let gap = c.settings_wire_gap * s;
        let (left, right) = (side.x1 + inset, rect.x1 - inset);
        let radius = self.radius(c.chip_radius);
        let panel = |b: &mut SceneBuilder, at: &str, r: Rect| b.rect(key.child(at), r, &RectStyle::fill(ink(wire.panel)).radius(radius).stroke(stroke, ink(wire.line)));
        let bar = Rect::new(left, rect.y0 + gap, right, rect.y0 + gap + c.settings_wire_bar_height * s);
        panel(b, "bar", bar);
        let top = bar.y1 + gap;
        let middle = f32::midpoint(left, right);
        let half = f32::midpoint(gap, 0.0);
        let tall = Rect::new(left, top, middle - half, rect.y1 - gap);
        let upper = Rect::new(middle + half, top, right, f32::midpoint(top, rect.y1) - half);
        let lower = Rect::new(upper.x0, upper.y1 + gap, right, rect.y1 - gap);
        for (at, r) in [("tall", tall), ("upper", upper), ("lower", lower)] {
            panel(b, at, r);
        }
        let mark = Rect::new(tall.x0 + gap, tall.y0 + gap, (tall.x0 + gap + (tall.width() - gap - gap) * (1.0 - c.settings_wire_side_ratio)).min(tall.x1), (tall.y0 + gap + c.settings_wire_bar_height * s).min(tall.y1));
        b.rect(key.child("mark"), mark, &RectStyle::fill(ink(wire.accent)).radius(radius));
    }

    fn orb(&self, b: &mut SceneBuilder, key: Key, rect: Rect, orb: &super::Orb) {
        let (c, s) = (self.p.c, self.p.s);
        let round = |r: Rect| f32::midpoint(r.width().min(r.height()), 0.0);
        let shade = self.p.cx.ink(ColourRole::FillShade).with_alpha(1.0);
        let (shadow, edge) = if orb.dark {
            (c.settings_theme_orb_shadow_dark_opacity, faded(self.p.cx.ink(ColourRole::FillTint).with_alpha(1.0), c.settings_theme_orb_edge_dark_opacity))
        } else {
            (c.settings_theme_orb_shadow_light_opacity, faded(shade, c.settings_theme_orb_edge_light_opacity))
        };
        let lift = Shadow { dx: 0.0, dy: c.settings_theme_orb_shadow_drop * s, blur: c.settings_theme_orb_shadow_blur * s, spread: 0.0, color: faded(shade, shadow * self.opacity) };
        b.shadow(key.child("shadow"), rect, round(rect), &lift);
        let ball = rect.inset(c.settings_theme_orb_rim * s);
        let (radius, size, blur) = (round(ball), ball.width().min(ball.height()), c.settings_theme_orb_blur * s);
        b.rect(key, ball, &RectStyle::fill(faded(orb.base, self.opacity)).radius(radius));
        let (gx, gy, ti) = (c.settings_theme_orb_glow_inset_x, c.settings_theme_orb_glow_inset_y, c.settings_theme_orb_tint_inset);
        let (glow_at, tint_at, middle) = if orb.dark {
            ([gx, 1.0 - gy], [1.0 - ti, ti], c.settings_theme_orb_glow_middle_dark)
        } else {
            ([1.0 - gx, gy], [ti, 1.0 - ti], c.settings_theme_orb_glow_middle_light)
        };
        let glow = faded(orb.glow, self.opacity);
        let glow = scene_marks::RadialStyle::new(glow, glow.with_alpha(0.0), glow_at, c.settings_theme_orb_glow_reach * size).middle(c.settings_theme_orb_glow_middle, 1.0 - middle);
        b.radial(key.child("glow"), ball, &glow.blur(blur).radius(radius));
        let tint = faded(orb.tint, c.settings_theme_orb_tint_opacity * self.opacity);
        let tint = scene_marks::RadialStyle::new(tint, tint.with_alpha(0.0), tint_at, c.settings_theme_orb_tint_reach * size);
        b.radial(key.child("tint"), ball, &tint.blur(blur).radius(radius));
        b.rect(key.child("edge"), ball, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(c.control_stroke * s, faded(edge, self.opacity)));
    }

    fn spectrum(&self, b: &mut SceneBuilder, key: Key, rect: Rect, hue: Option<f32>) {
        let c = self.p.c;
        let colour = |h: f32, s: f32, v: f32, alpha: f32| {
            let srgb = scene_style::Hsv { h, s, v }.srgb();
            faded(Color::rgba(srgb.r, srgb.g, srgb.b, u8::MAX), alpha * self.opacity)
        };
        let radius = self.radius(c.control_radius);
        let gradient = |from: Color, to: Color, horizontal: bool| scene_marks::GradientStyle::new(from, to, horizontal).radius(radius);
        match hue {
            Some(h) => {
                b.rect(key, rect, &RectStyle::fill(colour(h, 1.0, 1.0, 1.0)).radius(radius));
                b.gradient(key.child("white"), rect, &gradient(colour(0.0, 0.0, 1.0, 1.0), colour(0.0, 0.0, 1.0, 0.0), true));
                b.gradient(key.child("black"), rect, &gradient(colour(0.0, 0.0, 0.0, 0.0), colour(0.0, 0.0, 0.0, 1.0), false));
            }
            None => {
                let stops = scene_style::Hsv::SECTORS;
                for at in 0..stops {
                    let (from, to) = (f32::from(at) / f32::from(stops), f32::from(at + 1) / f32::from(stops));
                    let piece = Rect::new(rect.x0 + rect.width() * from, rect.y0, rect.x0 + rect.width() * to, rect.y1);
                    let corners = match at {
                        0 => scene_marks::Corners::ROUND_LEFT,
                        last if last == stops - 1 => scene_marks::Corners::ROUND_RIGHT,
                        _ => scene_marks::Corners::SQUARE,
                    };
                    b.gradient(key.child(("hue", at)), piece, &scene_marks::GradientStyle::new(colour(from, 1.0, 1.0, 1.0), colour(to, 1.0, 1.0, 1.0), true).radius(radius).corners(corners));
                }
            }
        }
        b.rect(key.child("edge"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(c.control_stroke * self.p.s, self.ink(c.divider_line)));
    }

    fn switch(&self, b: &mut SceneBuilder, key: Key, rect: Rect, on: bool, live: Live) {
        let c = self.p.c;
        let s = self.p.s;
        let round = f32::midpoint(rect.height(), 0.0);
        let style = if on {
            RectStyle::fill(self.ink(c.switch_on_band))
        } else {
            let band = if live.hovered || live.focused { c.button_hover_band } else { c.switch_band };
            RectStyle::fill(self.ink(band)).stroke(c.control_stroke * s, self.ink(c.switch_line))
        };
        b.rect(key, rect, &style.radius(round));
        let knob = f32::midpoint(c.switch_knob_size, 0.0) * s;
        let inset = c.switch_knob_inset * s;
        let x = if on { rect.x1 - inset - knob } else { rect.x0 + inset + knob };
        let y = f32::midpoint(rect.y0, rect.y1);
        b.rect(key.child("knob"), Rect::new(x - knob, y - knob, x + knob, y + knob), &RectStyle::fill(self.ink(c.switch_knob_tint)).radius(knob));
        if live.focused {
            self.ring(b, key, rect, round, false);
        }
    }

    fn line(&self, b: &mut SceneBuilder, key: Key, text: &str, role: TypeRole, rect: Rect, colour: Color) {
        let shaped = self.p.cx.shape(text, role, Some(rect.width() + self.p.s));
        let baseline = f32::midpoint(rect.y0, rect.y1) + f32::midpoint(shaped.ascent - shaped.descent, 0.0);
        b.text(key, Point::new(rect.x0.round(), baseline.round()), &shaped, colour);
    }

    fn mono(&self, b: &mut SceneBuilder, key: Key, text: &str, wrap: bool, rect: Rect, colour: Color) {
        let style = &self.p.cx.tokens.diagnostics;
        let height = style.line_height;
        let lines = super::layout::mono_lines(text, wrap, rect.width() + self.p.s, &|line| self.p.cx.text.width(line, style));
        for (at, line) in lines.iter().enumerate() {
            let top = rect.y0 + at as f32 * height;
            let shaped = self.p.cx.text.shape(line, style, Some(rect.width() + self.p.s));
            let baseline = f32::midpoint(top, top + height) + f32::midpoint(shaped.ascent - shaped.descent, 0.0);
            b.text(key.child(("line", at)), Point::new(rect.x0.round(), baseline.round()), &shaped, colour);
        }
    }

    fn text(&self, b: &mut SceneBuilder, key: Key, text: &str, role: TypeRole, lines: Lines, rect: Rect, colour: Color) {
        match lines {
            Lines::One => self.line(b, key, text, role, rect, colour),
            Lines::Wrap(most) => {
                let height = self.p.cx.tokens.type_scale.get(role).line_height;
                let wrapped = if most == 1 { vec![self.p.cx.fit_label(text, role, rect.width() + self.p.s)] } else { self.p.cx.wrap_clamped(text, role, rect.width() + self.p.s, most) };
                for (at, shaped) in wrapped.iter().enumerate() {
                    let top = rect.y0 + at as f32 * height;
                    let baseline = f32::midpoint(top, top + height) + f32::midpoint(shaped.ascent - shaped.descent, 0.0);
                    b.text(key.child(("line", at)), Point::new(rect.x0.round(), baseline.round()), shaped, colour);
                }
            }
        }
    }
}

impl Painter<'_> {
    pub fn build(&self, sheets: &[Sheet], overlay: &crate::spotlight::Overlay, skip: &[egui::Id], screen: Rect) -> (Build, Vec<(Arc<str>, ArtSize)>) {
        let mut out: Out<()> = Out::new();
        if !overlay.is_empty() {
            crate::spotlight::Paint { cx: self.cx, c: self.c, s: self.s, screen }.draw(&mut out.b, overlay);
        }
        for (n, sheet) in sheets.iter().enumerate() {
            if skip.contains(&sheet.id) {
                continue;
            }
            let at = Sheeted { p: self, opacity: sheet.opacity, origin: sheet.origin, corner: sheet.radius, elevation: sheet.elevation };
            if let Some(scrim) = sheet.scrim {
                out.b.rect(Key::of(("menu scrim", n)), at.r(scrim.translate(-sheet.origin.0, -sheet.origin.1)), &RectStyle::fill(faded(at.ink(self.c.scrim_band), self.c.scrim_opacity)));
            }
            self.sheet(&mut out, n, &at, sheet);
        }
        let (build, picture) = out.finish();
        (build, picture.wants.art)
    }

    fn sheet(&self, out: &mut Out<()>, n: usize, at: &Sheeted<'_>, sheet: &Sheet) {
        let c = self.c;
        for (k, placed) in sheet.laid.items.iter().enumerate() {
            let key = Key::of(("menu", n, k));
            let rect = at.r(placed.rect);
            if k == 0 {
                at.plate(&mut out.b, key, rect);
                continue;
            }
            let clip = placed.clip.map(|clip| out.b.clip(at.r(clip)));
            if let Some(clip) = clip {
                out.b.set_clip(clip);
            }
            match &placed.kind {
                Kind::Box | Kind::Scroll { .. } => {}
                Kind::Hit { look, live, .. } => at.hit(&mut out.b, key, rect, *look, *live),
                Kind::Text { text, role, ink, lines, dim } => {
                    let colour = if *dim { faded(at.ink(*ink), c.disabled_opacity) } else { at.ink(*ink) };
                    at.text(&mut out.b, key, text, *role, *lines, rect, colour);
                }
                Kind::Icon { icon, ink, dim } => {
                    let colour = if *dim { faded(at.ink(*ink), c.disabled_opacity) } else { at.ink(*ink) };
                    widget_core::icons::draw(out, key, rect, *icon, colour);
                }
                Kind::Art { art, radius } => widget_core::art::art(out, key, rect, art, radius * self.s, self.cx),
                Kind::Fill { role, radius, opacity } => out.b.rect(key, rect, &RectStyle::fill(faded(at.ink(*role), *opacity)).radius(radius * self.s)),
                Kind::Shape { fill, line, radius, corners } => {
                    let style = RectStyle::fill(fill.map_or(Color::TRANSPARENT, |role| at.ink(role))).radius(radius * self.s).corners(*corners);
                    let style = match line {
                        Some(role) => style.stroke(c.control_stroke * self.s, at.ink(*role)),
                        None => style,
                    };
                    out.b.rect(key, rect, &style);
                }
                Kind::Hatch { radius } => {
                    let hatch = scene_marks::Hatch { pitch: c.picker_hatch_pitch * self.s, width: c.picker_hatch_stroke * self.s, radius: radius * self.s, line: at.ink(ColourRole::MissingHatch), ground: at.ink(ColourRole::MissingFill) };
                    out.b.hatch(key, rect, &hatch);
                }
                Kind::Rule => {
                    if c.show_menu_separators {
                        out.b.rect(key, crate::style::divider(rect, self.cx.hairline()), &RectStyle::fill(at.ink(c.divider_line)));
                    }
                }
                Kind::Switch { on, live } => at.switch(&mut out.b, key, rect, *on, *live),
                Kind::Field { placeholder, empty } => {
                    if *empty && !placeholder.is_empty() {
                        at.line(&mut out.b, key, placeholder, c.field_font, rect, at.ink(c.quiet_ink));
                    }
                }
                Kind::Wire(wire) => at.wire(&mut out.b, key, rect, wire),
                Kind::Orb(orb) => at.orb(&mut out.b, key, rect, orb),
                Kind::Fading { text, role, ink, opacity } => at.line(&mut out.b, key, text, *role, rect, faded(at.ink(*ink), *opacity)),
                Kind::Mono { text, ink, wrap } => at.mono(&mut out.b, key, text, *wrap, rect, at.ink(*ink)),
                Kind::Fade { role, radius } => {
                    let to = at.ink(*role);
                    out.b.gradient(key, rect, &scene_marks::GradientStyle::new(to.with_alpha(0.0), to, false).radius(radius * self.s).corners(scene_marks::Corners::SQUARE));
                }
                Kind::Spectrum { hue } => at.spectrum(&mut out.b, key, rect, *hue),
                Kind::Plate { fill, line, width, radius } => {
                    let style = RectStyle::fill(fill.map_or(Color::TRANSPARENT, |(role, opacity)| faded(at.ink(role), opacity))).radius(radius * self.s);
                    let style = match line {
                        Some((role, opacity)) => style.stroke(width * self.s, faded(at.ink(*role), *opacity)),
                        None => style,
                    };
                    out.b.rect(key, rect, &style);
                }
                Kind::Swatch { colour, radius } => out.b.rect(key, rect, &RectStyle::fill(faded(*colour, at.opacity)).radius(radius * self.s)),
                Kind::Span { from, to, height, role, round } => {
                    let (x0, x1) = (rect.x0 + rect.width() * from.clamp(0.0, 1.0), rect.x0 + rect.width() * to.clamp(0.0, 1.0));
                    let half = f32::midpoint(height * self.s, 0.0);
                    let y = f32::midpoint(rect.y0, rect.y1);
                    let radius = if *round { half } else { 0.0 };
                    out.b.rect(key, Rect::new(x0, y - half, x1.max(x0 + self.s), y + half), &RectStyle::fill(at.ink(*role)).radius(radius));
                }
                Kind::Ring { left, role } => {
                    let centre = Point::new(f32::midpoint(rect.x0, rect.x1), f32::midpoint(rect.y0, rect.y1));
                    let width = c.focus_stroke * self.s;
                    let outer = f32::midpoint(rect.width().min(rect.height()), 0.0);
                    let radii = ((outer - width).max(0.0), outer);
                    out.b.sector(key.child("track"), centre, radii, (0.0, std::f32::consts::TAU), 0.0, at.ink(c.tab_track_band));
                    let start = -std::f32::consts::FRAC_PI_2;
                    out.b.sector(key, centre, radii, (start, start + std::f32::consts::TAU * left.clamp(0.0, 1.0)), 0.0, at.ink(*role));
                }
                Kind::Thumb { at: position } => {
                    let thumb = f32::midpoint(c.slider_thumb_size * self.s, 0.0);
                    let x = rect.x0 + thumb + (rect.width() - thumb - thumb) * position.clamp(0.0, 1.0);
                    let y = f32::midpoint(rect.y0, rect.y1);
                    let track = f32::midpoint(c.slider_track_height * self.s, 0.0);
                    out.b.rect(key.child("track"), Rect::new(rect.x0, y - track, rect.x1, y + track), &RectStyle::fill(at.ink(c.tab_track_band)).radius(track));
                    out.b.rect(key.child("fill"), Rect::new(rect.x0, y - track, x, y + track), &RectStyle::fill(at.ink(c.primary_band)).radius(track));
                    for (i, layer) in at.p.cx.tokens.lens.face(scene_style::LensFaceRole::Plain).shadow.iter().enumerate() {
                        out.b.shadow(key.child(("thumb shadow", i)), Rect::new(x - thumb, y - thumb, x + thumb, y + thumb), thumb, &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: faded(layer.colour.into(), at.opacity) });
                    }
                    out.b.rect(key.child("thumb"), Rect::new(x - thumb, y - thumb, x + thumb, y + thumb), &RectStyle::fill(at.ink(c.switch_knob_tint)).radius(thumb));
                }
            }
            if clip.is_some() {
                out.b.set_clip(ClipId::WIDGET);
            }
        }
    }
}
