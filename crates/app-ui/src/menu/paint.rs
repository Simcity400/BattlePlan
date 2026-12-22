use std::sync::Arc;

use scene_marks::{ArtSize, Build, ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, Shadow};
use scene_style::{ChromeStyle, ColourRole, RadiusRole, TypeRole};
use widget_core::Ctx;
use widget_core::out::Out;

use super::{Kind, Lines, Live, Look, Sheet};

pub struct Painter<'a> {
    pub cx: &'a Ctx<'a>,
    pub c: &'a ChromeStyle,
    pub frame: &'a scene_style::FrameStyle,
    pub s: f32,
}

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(f32::from(color.a()) / f32::from(u8::MAX) * opacity)
}

struct Sheeted<'p> {
    p: &'p Painter<'p>,
    opacity: f32,
    origin: (f32, f32),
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

    fn kit(&self) -> chrome_controls::scene::Paint<'_> {
        chrome_controls::scene::Paint { c: self.p.c, tokens: self.p.cx.tokens, scale: self.p.s, opacity: self.opacity }
    }

    fn ring(&self, b: &mut SceneBuilder, key: Key, rect: Rect, radius: f32, inset: bool) {
        chrome_controls::scene::ring(b, &self.kit(), key, rect, radius, inset);
    }

    fn hit(&self, b: &mut SceneBuilder, key: Key, rect: Rect, look: Look, live: Live) {
        use chrome_controls::scene;
        let c = self.p.c;
        let chip = self.radius(c.chip_radius);
        let kit = self.kit();
        let shown = live.painted(kit.tokens.motion.hover);
        let active = shown.intensity() > 0.0;
        match look {
            Look::Row { checked, danger } => scene::row(b, &kit, key, rect, checked, danger, shown),
            Look::Button(kind) => scene::button(b, &kit, key, rect, kind, shown),
            Look::Segment { sliding: true, .. } => {
                if shown.ring {
                    self.ring(b, key, rect, chip, false);
                }
            }
            Look::Segment { selected, .. } => scene::segment(b, &kit, key, rect, selected, shown),
            Look::Ghost { danger } => scene::icon_button(b, &kit, key, rect, danger, shown),
            Look::Pill { open } => {
                let face = scene::Live { hovered: true, pressed: shown.pressed || shown.hovered || open, ring: shown.ring || open, held: shown.held, ..Default::default() };
                scene::icon_face(b, &kit, key, rect, f32::midpoint(rect.height(), 0.0), false, face);
            }
            Look::TitleField if !active => {}
            Look::TitleField | Look::Field => scene::field(b, &kit, key, rect, false, live.focused || live.lit, shown.intensity()),
            Look::Refused => scene::field(b, &kit, key, rect, true, live.focused, shown.intensity()),
            Look::Search { holding } => scene::search(b, &kit, key, rect, holding, shown),
            Look::Nav { current } => scene::nav(b, &kit, key, rect, current, shown),
            Look::NavItem { current } => scene::nav_item(b, &kit, key, rect, current, shown),
            Look::Swatch { colour } => scene::swatch(b, &kit, key, rect, colour, chip, shown),
            Look::Cell { selected, ring, band, gap } => {
                let fill = if selected {
                    Some(self.ink(c.primary_band))
                } else if active {
                    Some(faded(self.ink(c.row_hover_band), shown.intensity()))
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
                if shown.ring {
                    self.ring(b, key, rect, chip, false);
                }
            }
            Look::Card { selected } => {
                let radius = self.radius(c.control_radius);
                let s = self.p.s;
                let style = if selected {
                    RectStyle::fill(self.ink(c.placeholder_band)).stroke(c.catalogue_card_selected_stroke * s, self.ink(c.guide_line))
                } else {
                    let fill = faded(self.ink(c.row_hover_band), shown.intensity());
                    RectStyle::fill(fill).stroke(c.control_stroke * s, self.ink(c.control_line))
                };
                b.rect(key, rect, &style.radius(radius));
                if shown.ring {
                    self.ring(b, key, rect, radius, false);
                }
            }
            Look::Tile { selected, filled } => {
                let radius = self.radius(c.overlay_radius);
                let s = self.p.s;
                let fill = if selected && filled {
                    self.ink(c.row_selected_band)
                } else {
                    kit.mix(c.button_band, c.row_hover_band, shown.intensity())
                };
                let (line, width) = if selected { (c.focus_line, c.settings_selected_stroke) } else { (c.divider_line, c.control_stroke) };
                b.rect(key, rect, &RectStyle::fill(fill).radius(radius).stroke(width * s, self.ink(line)));
                if shown.ring {
                    self.ring(b, key, rect, radius, false);
                }
            }
            Look::KeyGroup => chrome_controls::scene::keycap_group(b, &kit, key, rect, shown),
            Look::KeyField { refused } => chrome_controls::scene::keycap_field(b, &kit, key, rect, refused),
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
        use std::f32::consts::{FRAC_PI_6, PI};

        let (c, s) = (self.p.c, self.p.s);
        let edge_width = c.control_stroke * s;
        let rim_width = c.settings_theme_orb_rim * s;
        let ball = rect.inset(rim_width);
        let size = ball.width().min(ball.height());
        let radius = f32::midpoint(size, 0.0);
        let shade = self.p.cx.ink(ColourRole::FillShade);
        let light = self.p.cx.ink(ColourRole::FillTint);
        let (shadow, edge, middle) = if orb.dark {
            (c.settings_theme_orb_shadow_dark_opacity, faded(light, c.settings_theme_orb_edge_dark_opacity), c.settings_theme_orb_glow_middle_dark)
        } else {
            (c.settings_theme_orb_shadow_light_opacity, faded(shade, c.settings_theme_orb_edge_light_opacity), c.settings_theme_orb_glow_middle_light)
        };
        let lift = Shadow { dx: 0.0, dy: c.settings_theme_orb_shadow_drop * s, blur: c.settings_theme_orb_shadow_blur * s, spread: 0.0, color: faded(shade, shadow * self.opacity) };
        b.shadow(key.child("shadow"), ball, radius, &lift);
        let (x, y, inset) = (c.settings_theme_orb_glow_inset_x, c.settings_theme_orb_glow_inset_y, c.settings_theme_orb_tint_inset);
        let (accent_at, tint_at) = if orb.dark { ([1.0 - x, 1.0 - y], [inset, 1.0 - inset]) } else { ([x, y], [1.0 - inset, inset]) };
        let blur = c.settings_theme_orb_blur * s;
        let accent = scene_marks::RadialStyle::new(faded(orb.glow, self.opacity), faded(orb.base, self.opacity), accent_at, c.settings_theme_orb_glow_reach * size);
        b.radial(key, ball, &accent.middle(c.settings_theme_orb_glow_middle, 1.0 - middle).blur(blur).radius(radius));
        let tint = faded(orb.tint, c.settings_theme_orb_tint_opacity * self.opacity);
        b.radial(key.child("tint"), ball, &scene_marks::RadialStyle::new(tint, Color::TRANSPARENT, tint_at, c.settings_theme_orb_tint_reach * size).blur(blur).radius(radius));

        let centre = f32::midpoint(0.0, 1.0);
        let rim = scene_marks::RadialStyle::new(Color::TRANSPARENT, faded(orb.glow, c.settings_theme_orb_tint_opacity * self.opacity), [centre, centre], radius);
        b.radial(key.child("rim"), ball, &rim.middle(1.0 - inset, 0.0).blur(blur).radius(radius));
        let glint = scene_marks::RadialStyle::new(faded(light, self.opacity), Color::TRANSPARENT, [x, y], inset * size);
        b.radial(key.child("glint"), ball, &glint.middle(y, 1.0 - y).radius(radius));
        let gleam = faded(light, (1.0 - middle) * self.opacity);
        let return_light = scene_marks::RadialStyle::new(gleam, Color::TRANSPARENT, [1.0 - x, 1.0 - inset], c.settings_theme_orb_tint_reach * radius);
        b.radial(key.child("return"), ball, &return_light.blur(blur).radius(radius));
        let angle = (y - centre).atan2(x - centre);
        let outer = (radius - edge_width - rim_width).max(0.0);
        let rims = ((outer - edge_width).max(0.0), outer);
        for (name, direction) in [("lit", angle), ("refracted", angle + PI)] {
            b.sector(key.child(name), ball.centre(), rims, (direction - FRAC_PI_6, direction + FRAC_PI_6), 0.0, gleam);
        }
        b.rect(key.child("edge"), ball, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(edge_width, faded(edge, self.opacity)));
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
            Lines::Counts(most, accent) => {
                let measure = super::layout::Text { tokens: self.p.cx.tokens, measure: &self.p.cx.text };
                let style = self.p.cx.tokens.type_scale.get(role);
                let width = rect.width() + self.p.s;
                for (at, line) in measure.wrap(text, role, width, most.max(1), true).iter().enumerate() {
                    let top = rect.y0 + at as f32 * style.line_height;
                    let row = Rect::new(rect.x0, top, rect.x1, top + style.line_height);
                    let key = key.child(("line", at));
                    if self.p.cx.text.width(line, &style) > width {
                        self.line(b, key, line, role, row, colour);
                        continue;
                    }
                    let draw = |b: &mut SceneBuilder, start: usize, end: usize, ink| {
                        let x = rect.x0 + self.p.cx.text.width(&line[..start], &style);
                        self.line(b, key.child(start), &line[start..end], role, Rect { x0: x, ..row }, ink);
                    };
                    let mut cursor = 0;
                    for (start, mark) in line.match_indices('×') {
                        let tail = &line[start + mark.len()..];
                        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
                        if digits == 0 || !line[..start].ends_with(' ') || !(digits == tail.len() || tail[digits..].starts_with([',', ' '])) {
                            continue;
                        }
                        draw(b, cursor, start, colour);
                        cursor = start + mark.len() + digits;
                        draw(b, start, cursor, self.ink(accent));
                    }
                    if cursor < line.len() {
                        draw(b, cursor, line.len(), colour);
                    }
                }
            }
            Lines::Path => {
                let measure = super::layout::Text { tokens: self.p.cx.tokens, measure: &self.p.cx.text };
                let height = self.p.cx.tokens.type_scale.get(role).line_height;
                for (at, part) in measure.path_lines(text, role, rect.width() + self.p.s).into_iter().enumerate() {
                    let top = rect.y0 + at as f32 * height;
                    self.line(b, key.child(("line", at)), part, role, Rect::new(rect.x0, top, rect.x1, top + height), colour);
                }
            }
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
            if skip.contains(&sheet.id) || sheet.page {
                continue;
            }
            let at = Sheeted { p: self, opacity: sheet.opacity, origin: sheet.origin };
            if let Some(scrim) = sheet.scrim {
                out.b.rect(Key::of(("menu scrim", n)), at.r(scrim.translate(-sheet.origin.0, -sheet.origin.1)), &RectStyle::fill(at.ink(self.c.scrim_light_band)));
            }
            self.sheet(&mut out, n, &at, sheet);
        }
        let (build, picture) = out.finish();
        (build, picture.wants.art)
    }

    pub fn build_page(&self, sheets: &[Sheet]) -> Option<(Build, Vec<(Arc<str>, ArtSize)>)> {
        let sheet = sheets.iter().find(|sheet| sheet.page)?;
        let mut out: Out<()> = Out::new();
        self.sheet(&mut out, 0, &Sheeted { p: self, opacity: sheet.opacity, origin: sheet.origin }, sheet);
        let (build, picture) = out.finish();
        Some((build, picture.wants.art))
    }

    fn sheet(&self, out: &mut Out<()>, n: usize, at: &Sheeted<'_>, sheet: &Sheet) {
        let c = self.c;
        for (k, placed) in sheet.laid.items.iter().enumerate() {
            let key = Key::of(("menu", n, k));
            let rect = at.r(placed.rect);
            if k == 0 && sheet.page {
                continue;
            }
            if k == 0 {
                let radius = sheet.radius.map_or(0.0, |role| at.radius(role));
                chrome_controls::scene::floating_surface(&mut out.b, &at.kit(), key, rect, sheet.surface, radius, sheet.elevation);
                continue;
            }
            let clip = placed.clip.map(|clip| out.b.clip(at.r(clip)));
            if let Some(clip) = clip {
                out.b.set_clip(clip);
            }
            match &placed.kind {
                Kind::Box | Kind::Scroll { .. } => {}
                Kind::Hit { look, live, .. } => at.hit(&mut out.b, key, rect, *look, *live),
                Kind::SegmentTrack { .. } => chrome_controls::scene::track(&mut out.b, &at.kit(), key, rect),
                Kind::SlidingSegment { .. } => chrome_controls::scene::segment(&mut out.b, &at.kit(), key, rect, true, Default::default()),
                Kind::Text { text, role, ink, lines, dim } => {
                    let colour = if *dim { faded(at.ink(*ink), c.disabled_opacity) } else { at.ink(*ink) };
                    at.text(&mut out.b, key, text, *role, *lines, rect, colour);
                }
                Kind::Icon { icon, ink, dim } => {
                    let colour = if *dim { faded(at.ink(*ink), c.disabled_opacity) } else { at.ink(*ink) };
                    widget_core::icons::draw(out, key, rect, *icon, colour);
                }
                Kind::Art { art, radius } => widget_core::art::art_toned(out, key, rect, art, radius * self.s, widget_core::flag::Tone { opacity: at.opacity, ..widget_core::flag::Tone::FULL }, self.cx),
                Kind::InlineArt(art) => {
                    widget_core::art::trimmed_icon(out, key, rect, art, at.opacity, self.cx);
                }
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
                Kind::Switch { value, position, live } => chrome_controls::scene::switch(&mut out.b, &at.kit(), key, rect, *value, *position, live.painted(at.p.cx.tokens.motion.hover)),
                Kind::Field { placeholder, empty, heading } => {
                    if *empty && !placeholder.is_empty() {
                        let (font, ink) = if *heading { (c.heading_font, c.overlay_ink) } else { (c.field_font, c.quiet_ink) };
                        at.line(&mut out.b, key, placeholder, font, rect, at.ink(ink));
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
                Kind::Swatch { sample, radius } => widget_core::paint::draw_swatch(&mut out.b, key, rect, *sample, radius * self.s, self.cx),
                Kind::Samples { colours } => chrome_controls::scene::samples(&mut out.b, &at.kit(), key, rect, colours, self.cx.radius(c.chip_radius)),
                Kind::Span { from, to, height, role, round } => {
                    let (x0, x1) = (rect.x0 + rect.width() * from.clamp(0.0, 1.0), rect.x0 + rect.width() * to.clamp(0.0, 1.0));
                    let half = f32::midpoint(height * self.s, 0.0);
                    let y = f32::midpoint(rect.y0, rect.y1);
                    let radius = if *round { half } else { 0.0 };
                    out.b.rect(key, Rect::new(x0, y - half, x1.max(x0 + self.s), y + half), &RectStyle::fill(at.ink(*role)).radius(radius));
                }
                Kind::Focus { radius } => at.ring(&mut out.b, key, rect, radius * self.s, false),
                Kind::Spinner { reduced } => {
                    let outer = f32::midpoint(rect.width().min(rect.height()), 0.0);
                    let radii = ((outer - c.bar_ring_stroke * self.s).max(0.0), outer);
                    let turn = if *reduced { 0.0 } else { widget_core::pose::seconds(self.frame.spinner_turn_ms) };
                    out.b.sector(key.child("track"), rect.centre(), radii, (0.0, std::f32::consts::TAU), 0.0, at.ink(c.shell_track));
                    out.b.turning_arc(key, rect.centre(), radii, std::f32::consts::FRAC_PI_2, turn, at.ink(c.shell_accent_tint));
                }
                Kind::Ring { left, role } => {
                    let centre = Point::new(f32::midpoint(rect.x0, rect.x1), f32::midpoint(rect.y0, rect.y1));
                    let width = c.focus_stroke * self.s;
                    let outer = f32::midpoint(rect.width().min(rect.height()), 0.0);
                    let radii = ((outer - width).max(0.0), outer);
                    out.b.sector(key.child("track"), centre, radii, (0.0, std::f32::consts::TAU), 0.0, at.ink(c.shell_track));
                    let start = -std::f32::consts::FRAC_PI_2;
                    out.b.sector(key, centre, radii, (start, start + std::f32::consts::TAU * left.clamp(0.0, 1.0)), 0.0, at.ink(*role));
                }
                Kind::Keycap { lit, opacity } => {
                    let kit = at.kit();
                    chrome_controls::scene::keycap_face(&mut out.b, &chrome_controls::scene::Paint { opacity: kit.opacity * opacity, ..kit }, key, rect, *lit);
                }
                Kind::Line(line) => {
                    let paint = crate::frame::track::LinePaint { cx: self.cx, c, s: self.s, dim: 1.0, opacity: at.opacity, clip: clip.unwrap_or(ClipId::WIDGET) };
                    let tl = placed.rect.translate(at.origin.0, at.origin.1);
                    paint.track(out, line, tl);
                    paint.knob(out, line, tl);
                }
                Kind::Thumb { at: position, live } => chrome_controls::scene::slider(&mut out.b, &at.kit(), key, rect, *position, live.painted(at.p.cx.tokens.motion.hover)),
            }
            if clip.is_some() {
                out.b.set_clip(ClipId::WIDGET);
            }
        }
        let f = self.frame;
        for (k, rail) in sheet.laid.rails(f) {
            let radius = f32::midpoint(f.rail_width, 0.0) * self.s;
            out.b.rect(Key::of(("menu", n, "rail", k)), at.r(rail.track), &RectStyle::fill(at.ink(f.rail_track)).radius(radius));
            out.b.rect(Key::of(("menu", n, "rail thumb", k)), at.r(rail.thumb), &RectStyle::fill(at.ink(f.rail_mark)).radius(radius));
        }
    }
}
