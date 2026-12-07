use crate::art::Flag;
use crate::icons;
use crate::layout::{Ctl, Face, Font, Hover, InkRole, Kind, Laid, Placed, Plane, Zone};
use crate::look::{self, Look};
use scene_style::{LensFaceRole, Mode};
use crate::timeline::{self, LEVELS, PARENT, View};
use scene_marks::{ArtId, Build, ClipId, Color, GlassSource, Hatch, Key, LensGlass, Point, Rect, RectStyle, SceneBuilder, Shadow, TextMeasure, Through};
use scene_text::TextSystem;

pub const MAP: ArtId = ArtId(100);
pub const MEDAL: ArtId = ArtId(101);

pub fn flag_art(f: Flag) -> ArtId {
    ArtId(f.index())
}

pub const B: f32 = 24.0;
const LABEL_Y: f32 = 49.0;
const PAD: f32 = 14.0;
pub const KW: f32 = 108.0;
const LABEL_GAP: f64 = 70.0;
const MINOR_GAP: f64 = 6.0;

#[derive(Clone, Debug)]
pub struct State {
    pub view: View,
    pub hovered: Option<Ctl>,
    pub pressed: Option<Ctl>,
    pub glow: Vec<(Ctl, f32)>,
    pub refract: bool,
    pub stress: Option<bool>,
}

impl State {
    pub fn rest(refract: bool) -> Self {
        State { view: View::whole(), hovered: None, pressed: None, glow: Vec::new(), refract, stress: None }
    }

    fn glow_of(&self, ctl: Ctl) -> f32 {
        self.glow.iter().find(|(c, _)| *c == ctl).map_or(if self.hovered == Some(ctl) { 1.0 } else { 0.0 }, |(_, a)| *a)
    }
}

pub struct Painter<'a> {
    pub look: &'a Look,
    pub laid: &'a Laid,
    pub state: &'a State,
    pub text: &'a TextSystem,
    pub s: f32,
}

#[derive(Clone, Copy)]
struct Pose {
    centre: Point,
    scale: f32,
    dy: f32,
    lift: f32,
}

impl Pose {
    const REST: Pose = Pose { centre: Point { x: 0.0, y: 0.0 }, scale: 1.0, dy: 0.0, lift: 1.0 };

    fn point(&self, p: Point) -> Point {
        Point::new(self.centre.x + (p.x - self.centre.x) * self.scale, self.centre.y + (p.y - self.centre.y) * self.scale + self.dy)
    }

    fn rect(&self, r: Rect) -> Rect {
        let (a, b) = (self.point(Point::new(r.x0, r.y0)), self.point(Point::new(r.x1, r.y1)));
        Rect::new(a.x, a.y, b.x, b.y)
    }
}

impl Painter<'_> {
    fn r(&self, r: Rect) -> Rect {
        Rect::new(r.x0 * self.s, r.y0 * self.s, r.x1 * self.s, r.y1 * self.s)
    }

    fn ink(&self, role: InkRole) -> Color {
        let i = &self.look.ink;
        match role {
            InkRole::Text => i.text,
            InkRole::Text2 => i.text_2,
            InkRole::Text3 => i.text_3,
            InkRole::TintInk => self.look.glass.face(LensFaceRole::Tint).ink.into(),
            InkRole::Sep => i.sep,
        }
    }

    fn pose(&self, owner: Option<usize>) -> Pose {
        let Some(o) = owner else { return Pose::REST };
        let Kind::Control(ctl, skin) = self.laid.items[o].kind else { return Pose::REST };
        let c = self.laid.items[o].rect.centre();
        let centre = Point::new(c.x * self.s, c.y * self.s);
        let h = &self.look.glass.hover;
        if skin.press && self.state.pressed == Some(ctl) {
            return Pose { centre, scale: h.press_scale, dy: 0.0, lift: h.press_lift };
        }
        match skin.hover {
            Hover::Lift { raise, .. } if self.state.hovered == Some(ctl) => Pose { centre, scale: 1.0, dy: if raise { -h.raise } else { 0.0 }, lift: h.lift },
            _ => Pose { centre, ..Pose::REST },
        }
    }

    fn lens(&self, b: &mut SceneBuilder, key: Key, rect: Rect, radius: f32, face: Face, refracts: bool, lift: f32, shadow: [Shadow; 2], through: Through) {
        let g = &self.look.glass;
        for (i, sh) in shadow.iter().enumerate() {
            b.shadow(key.child(("shadow", i)), rect, radius, sh);
        }
        b.lens(
            key,
            rect,
            radius,
            &LensGlass { lens: Look::lens_id(face), flat_tint: g.flat.into(), frost: g.frost.blur, through, refracts: refracts && self.state.refract, lift, fade: 0.0, source: GlassSource::Live },
        );
    }

    fn face_shadow(&self, face: Face, hover_shadow: bool) -> [Shadow; 2] {
        let g = &self.look.glass;
        look::shadows(if hover_shadow { g.hover.shadow } else { g.face(Look::face(face)).shadow })
    }

    fn through(&self, i: usize) -> Through {
        let own = self.look.frosted();
        let nested = matches!(self.laid.items[i].kind, Kind::Control(Ctl::Play, _));
        let Some(joined) = self.laid.items.iter().find(|p| p.kind == Kind::Joined).filter(|_| nested) else { return own };
        let (j, c) = (joined.rect, self.laid.items[i].rect.centre());
        let uv = [(c.x - j.x0) / j.width().max(1.0), (c.y - j.y0) / j.height().max(1.0)];
        own.then(1.0, 1.0, self.look.glass.fill_at(LensFaceRole::Plain, uv).into())
    }

    fn text_at(&self, b: &mut SceneBuilder, key: Key, t: &str, font: Font, rect: Rect, centred: bool, pose: Pose, color: Color) {
        let shaped = self.text.shape(t, &font.style(self.s), None);
        let r = self.r(rect);
        let x = if centred { (r.x0 + r.x1 - shaped.width) * 0.5 } else { r.x0 };
        let baseline = (r.y0 + r.y1) * 0.5 + (shaped.ascent - shaped.descent) * 0.5;
        b.text(key, pose.point(Point::new(x, baseline)), &shaped, color);
    }

    fn item(&self, b: &mut SceneBuilder, i: usize, p: &Placed) {
        let key = Key::of(("item", i));
        let pose = self.pose(p.owner);
        let hovered_owner = p.owner.and_then(|o| match self.laid.items[o].kind {
            Kind::Control(c, s) if self.state.hovered == Some(c) && matches!(s.hover, Hover::Glow | Hover::Fill | Hover::Fill2 | Hover::Close) => Some(s.hover),
            _ => None,
        });
        match &p.kind {
            Kind::Box => {}
            Kind::Control(ctl, skin) => {
                let rect = self.r(p.rect);
                let radius = skin.radius * self.s;
                if let Some((face, refracts)) = skin.glass {
                    let hover_shadow = matches!(skin.hover, Hover::Lift { shadow: true, .. }) && self.state.hovered == Some(*ctl);
                    self.lens(b, key, pose.rect(rect), radius * pose.scale, face, refracts, pose.lift, self.face_shadow(face, hover_shadow), self.through(i));
                } else {
                    let glow: Color = self.look.glass.hover.glow.into();
                    let fill = match skin.hover {
                        Hover::Glow => {
                            let a = self.state.glow_of(*ctl);
                            (a > 0.0).then(|| glow.with_alpha(f32::from(glow.a()) / 255.0 * a))
                        }
                        Hover::Fill if self.state.hovered == Some(*ctl) => Some(self.look.ink.fill_soft),
                        Hover::Fill2 if self.state.hovered == Some(*ctl) => Some(self.look.ink.fill_soft_2),
                        Hover::Close if self.state.hovered == Some(*ctl) => Some(self.look.ink.close_hover),
                        _ => None,
                    };
                    if let Some(c) = fill {
                        b.rect(key, rect, &RectStyle::fill(c).radius(radius));
                    }
                }
                match ctl {
                    Ctl::Zoom => self.slider(b, p.rect),
                    Ctl::Timeline => self.track(b, p.rect),
                    _ => {}
                }
            }
            Kind::Brand => self.lens(b, key, self.r(p.rect), 10.0 * self.s, Face::Tint, true, 1.0, self.face_shadow(Face::Tint, false), self.look.frosted()),
            Kind::Joined => self.lens(b, key, self.r(p.rect), p.rect.height() * 0.5 * self.s, Face::Plain, true, 1.0, self.face_shadow(Face::Plain, false), self.look.frosted()),
            Kind::Text { text, font, ink, centred } => {
                let color = match (hovered_owner, ink) {
                    (Some(Hover::Close), _) => Color::hex(0xffffff),
                    _ => self.ink(*ink),
                };
                self.text_at(b, key, text, *font, p.rect, *centred, pose, color);
            }
            Kind::Icon { ico, stroke, ink, rotate, nudge } => {
                let color = match (hovered_owner, ink) {
                    (Some(Hover::Close), _) => Color::hex(0xffffff),
                    (Some(_), InkRole::Text2) => self.look.ink.text,
                    _ => self.ink(*ink),
                };
                let frame = pose.rect(self.r(p.rect.translate(*nudge, 0.0)));
                icons::draw(b, key, *ico, frame, *stroke, color, *rotate);
            }
            Kind::Flag(f) => {
                let r = pose.rect(self.r(p.rect));
                b.shadow(key.child("shadow"), r, 3.5 * self.s, &Shadow { dx: 0.0, dy: self.s, blur: 2.0 * self.s, spread: 0.0, color: Color::rgba(0, 0, 0, 31) });
                b.art(key, r, flag_art(*f), 3.5 * self.s, Color::hex(0xffffff));
            }
            Kind::Medal(_) => {
                let r = self.r(p.rect);
                b.shadow(key.child("shadow"), r, r.width() * 0.5, &Shadow { dx: 0.0, dy: 3.0 * self.s, blur: 10.0 * self.s, spread: -3.0 * self.s, color: Color::rgba(0, 0, 0, 89) });
                b.art(key, r, MEDAL, r.width() * 0.5, Color::hex(0xffffff));
            }
            Kind::Rule(ink) => b.rect(key, self.r(p.rect), &RectStyle::fill(self.ink(*ink))),
            Kind::Pill => {
                let tinted = p.owner.is_some_and(|o| matches!(self.laid.items[o].kind, Kind::Control(_, s) if s.glass == Some((Face::Tint, true))));
                let fill = if tinted { if self.look.mode == Mode::Light { look::white(0.3) } else { look::white(0.1) } } else { self.look.ink.fill_soft };
                b.rect(key, pose.rect(self.r(p.rect)), &RectStyle::fill(fill).radius(10.0 * self.s));
            }
        }
    }

    pub fn widget(&self, zones: &[Zone], plane: Plane) -> Build {
        let mut b = SceneBuilder::new();
        for (i, p) in self.laid.items.iter().enumerate() {
            if p.plane == plane && zones.contains(&p.zone) {
                self.item(&mut b, i, p);
            }
        }
        if plane == Plane::Glass && zones.contains(&Zone::Bar) {
            self.knob(&mut b);
        }
        b.finish()
    }

    pub fn page(&self) -> Build {
        let mut b = SceneBuilder::new();
        let pane = self.r(self.laid.pane());
        let radius = self.look.ground.pane_radius * self.s;
        let wide = Rect::new(pane.x0, pane.y0, pane.x1 + radius, pane.y1);
        b.art(Key::of("map"), wide, MAP, radius, Color::hex(0xffffff));
        let edge = radius + self.s;
        let bands = [
            Rect::new(wide.x0, wide.y0, wide.x0 + edge, wide.y1),
            Rect::new(wide.x0 + edge, wide.y0, wide.x1, wide.y0 + 2.0 * self.s),
            Rect::new(wide.x0 + edge, wide.y1 - 2.0 * self.s, wide.x1, wide.y1),
        ];
        for (i, band) in bands.into_iter().enumerate() {
            let clip = b.clip(band);
            b.set_clip(clip);
            b.rect(Key::of(("rim", i)), wide, &RectStyle::fill(Color::TRANSPARENT).stroke(self.s, self.look.ground.pane_rim).radius(radius));
        }
        b.set_clip(ClipId::WIDGET);
        b.finish()
    }

    pub fn stress(&self) -> Build {
        let mut b = SceneBuilder::new();
        if let Some(refracts) = self.state.stress {
            let g = &self.look.glass;
            let pane = self.r(self.laid.pane());
            b.lens(Key::of("stress"), pane, 22.0 * self.s, &LensGlass { lens: look::PLAIN, flat_tint: g.flat.into(), frost: g.frost.blur, through: self.look.frosted(), refracts, lift: 1.0, fade: 0.0, source: GlassSource::Live });
        }
        b.finish()
    }

    pub fn veil(&self) -> Build {
        let mut b = SceneBuilder::new();
        let v = &self.look.glass.veil;
        let bar = self.r(self.laid.bar());
        let rect = Rect::new(bar.x0, bar.y0, bar.x1, bar.y1 + v.reach);
        b.lens(
            Key::of("veil"),
            rect,
            0.0,
            &LensGlass { lens: look::VEIL, flat_tint: v.fill.into(), frost: v.frost.blur, through: Through::frosted(v.frost.saturation, v.frost.brightness), refracts: false, lift: 1.0, fade: v.fade, source: GlassSource::Live },
        );
        b.finish()
    }

    fn slider(&self, b: &mut SceneBuilder, r: Rect) {
        let p = timeline::zoom_position(self.state.view.span()) as f32;
        let ink = &self.look.ink;
        let track = Rect::new(r.x0, r.y0 + 10.5, r.x1, r.y0 + 13.5);
        b.rect(Key::of("zoom-track"), self.r(track), &RectStyle::fill(ink.fill_soft_2).radius(2.0 * self.s));
        let x = r.x0 + r.width() * p;
        if p > 0.0 {
            b.rect(Key::of("zoom-fill"), self.r(Rect::new(r.x0, track.y0, x, track.y1)), &RectStyle::fill(ink.text_2).radius(2.0 * self.s));
        }
        let thumb = self.r(Rect::new(x - 10.0, r.y0 + 2.0, x + 10.0, r.y0 + 22.0));
        let s = self.s;
        b.shadow(Key::of("thumb-shadow-0"), thumb, 10.0 * s, &Shadow { dx: 0.0, dy: s, blur: 2.0 * s, spread: 0.0, color: Color::rgba(0, 0, 0, 36) });
        b.shadow(Key::of("thumb-shadow-1"), thumb, 10.0 * s, &Shadow { dx: 0.0, dy: 4.0 * s, blur: 10.0 * s, spread: -3.0 * s, color: Color::rgba(0, 0, 0, 64) });
        b.rect(Key::of("thumb"), thumb, &RectStyle::fill(ink.thumb).radius(10.0 * s));
    }

    fn geometry(&self, tl: Rect) -> (f32, f32, f32, f32, bool, f32) {
        let v = &self.state.view;
        let w = tl.width();
        let (left, right) = (PAD, w - PAD);
        let inner = w - 2.0 * PAD;
        let x_of = |h: f64| PAD + ((h - v.from) / (v.to - v.from)) as f32 * inner;
        let px = x_of(v.playhead);
        let on = px >= left - 0.5 && px <= right + 0.5;
        let kx = px.clamp(KW / 2.0 + 2.0, w - KW / 2.0 - 2.0);
        (left, right, inner, px, on, kx)
    }

    fn track(&self, b: &mut SceneBuilder, tl: Rect) {
        let v = self.state.view;
        let ink = &self.look.ink;
        let (left, right, inner, px, on, kx) = self.geometry(tl);
        let x_of = |h: f64| PAD + ((h - v.from) / (v.to - v.from)) as f32 * inner;
        let at = |x: f32, y: f32| Point::new(tl.x0 + x, tl.y0 + y);
        let lr = |x0: f32, y0: f32, x1: f32, y1: f32| self.r(Rect::new(tl.x0 + x0, tl.y0 + y0, tl.x0 + x1, tl.y0 + y1));
        let snap = |x: f32| (x * self.s).round() / self.s;
        let total = timeline::total();
        let gap = timeline::gap();
        let in_gap = |h: f64| h > gap[0] && h < gap[1];
        let (c0, c1) = if on { (kx - KW / 2.0 + 18.0, kx + KW / 2.0 - 18.0) } else { (f32::NAN, f32::NAN) };
        let clear_y = B + 13.0;
        let sides: Vec<ClipId> = if on {
            vec![b.clip(lr(-1.0, 0.0, c0, clear_y)), b.clip(lr(c1, 0.0, tl.width() + 1.0, clear_y))]
        } else {
            vec![b.clip(lr(-1.0, 0.0, tl.width() + 1.0, clear_y))]
        };
        let (g0, g1) = (x_of(gap[0]), x_of(gap[1]));
        for (si, clip) in sides.iter().enumerate() {
            b.set_clip(*clip);
            for (k, (a, z)) in [(left, g0 - 2.0), (g1 + 2.0, right)].into_iter().enumerate() {
                for (layer, (x1, color)) in [(z, ink.fill_soft_2), (z.min(px), ink.text_2.with_alpha(f32::from(ink.text_2.a()) / 255.0 * 0.85))].into_iter().enumerate() {
                    let (x0, x1) = (a.max(left), x1.min(right));
                    if x1 - x0 > 0.0 {
                        b.rect(Key::of(("bar", si, k, layer)), lr(x0, B - 1.5, x1, B + 1.5), &RectStyle::fill(color).radius(1.5 * self.s));
                    }
                }
            }
            let (h0, h1) = (g0.max(left), g1.min(right));
            if h1 > h0 {
                b.hatch(Key::of(("gap", si)), lr(h0, B - 4.0, h1, B + 4.0), &Hatch { pitch: 3.5 * self.s, width: self.s, radius: 2.0 * self.s, line: ink.missing_hatch, ground: Color::TRANSPARENT });
            }
        }
        b.set_clip(ClipId::WIDGET);
        let ticks = b.clip(lr(left - 1.0, 0.0, right + 1.0, 60.0 - 7.0));
        b.set_clip(ticks);
        let pph = f64::from(inner) / v.span();
        let mut li = LEVELS.len() - 1;
        while li > 0 && LEVELS[li].approx * pph < LABEL_GAP {
            li -= 1;
        }
        let pi = PARENT[li];
        let mi = (li + 1..LEVELS.len()).rev().find(|&k| LEVELS[k].approx * pph >= MINOR_GAP);
        let margin = v.span() * 0.03;
        let (from, to) = (v.from - margin, v.to + margin);
        let majors = if pi >= 0 { timeline::boundaries(LEVELS[pi as usize], from, to) } else { Vec::new() };
        let labels = timeline::boundaries(LEVELS[li], from, to);
        let minors = mi.map_or_else(Vec::new, |m| timeline::boundaries(LEVELS[m], from, to));
        let key = |h: f64| h.round() as i64;
        let major_set: std::collections::HashSet<i64> = majors.iter().map(|&h| key(h)).collect();
        let label_set: std::collections::HashSet<i64> = labels.iter().map(|&h| key(h)).collect();
        let mut n = 0usize;
        let mut tick = |b: &mut SceneBuilder, h: f64, base: f32, ap: f32, aa: f32, w: f32| {
            let x = x_of(h);
            if on && x + w * 0.5 > c0 && x - w * 0.5 < c1 {
                return;
            }
            let played = x <= px;
            let alpha = if played { ap } else { aa } * if in_gap(h) { 0.35 } else { 1.0 };
            let c = if played { ink.text_2 } else { ink.text_3 };
            let x0 = snap(x) - w * 0.5;
            b.rect(Key::of(("tick", n)), lr(x0, B - 4.5 - base, x0 + w, B - 4.5), &RectStyle::fill(c.with_alpha(f32::from(c.a()) / 255.0 * alpha)));
            n += 1;
        };
        for &h in &minors {
            if !label_set.contains(&key(h)) && !major_set.contains(&key(h)) {
                tick(b, h, 3.5, 0.38, 0.3, 1.0);
            }
        }
        for &h in &labels {
            if !major_set.contains(&key(h)) {
                tick(b, h, 7.0, 0.66, 0.5, 1.0);
            }
        }
        for &h in &majors {
            tick(b, h, 12.0, 0.95, 0.75, 1.5);
        }
        let mut taken: Vec<(f32, f32)> = Vec::new();
        let mut put = |b: &mut SceneBuilder, t: String, x: f32, major: bool, anchor_left: bool| {
            let font = Font::new(10.5, if major { 600 } else { 500 });
            let style = font.style(self.s);
            let w = self.text.width(&t, &style) / self.s;
            let a = (if anchor_left { x } else { x - w / 2.0 }).clamp(left, right - w);
            if !taken.iter().all(|&(c, d)| a + w < c - 8.0 || a > d + 8.0) {
                return;
            }
            taken.push((a, a + w));
            let c = if major && x <= px { ink.text_2 } else { ink.text_3 };
            let shaped = self.text.shape(&t, &style, None);
            let o = at(a, LABEL_Y);
            b.text(Key::of(("label", taken.len())), Point::new((o.x * self.s).round(), (o.y * self.s).round()), &shaped, c);
        };
        for &h in &majors {
            put(b, timeline::major_of(LEVELS[li], h), x_of(h), true, false);
        }
        if pi >= 0 {
            let parent = LEVELS[pi as usize];
            let before = timeline::boundaries(parent, v.from - parent.approx * 1.2, v.from);
            let h = before.last().copied().unwrap_or(0.0);
            if x_of(h) < left + 2.0 {
                put(b, timeline::major_of(LEVELS[li], h), left, true, true);
            }
        }
        for &h in &labels {
            if !major_set.contains(&key(h)) {
                put(b, timeline::label_of(LEVELS[li], h), x_of(h), false, false);
            }
        }
        b.set_clip(ClipId::WIDGET);
        let zoomed = ((1.0 - v.span() / total) * 6.0).clamp(0.0, 1.0) as f32;
        if zoomed > 0.01 {
            let y = 60.0 - 4.0;
            let strip_x = |h: f64| PAD + (h / total) as f32 * inner;
            let fade = |c: Color| c.with_alpha(f32::from(c.a()) / 255.0 * zoomed);
            b.rect(Key::of("strip"), lr(left, y, left + inner, y + 3.0), &RectStyle::fill(fade(ink.fill_soft_2)).radius(1.5 * self.s));
            let (a, z) = (strip_x(v.from), strip_x(v.to).max(strip_x(v.from) + 8.0));
            b.rect(Key::of("strip-view"), lr(a, y - 1.0, z, y + 4.0), &RectStyle::fill(fade(ink.text_3)).radius(2.5 * self.s));
            let x = snap(strip_x(v.playhead));
            b.rect(Key::of("strip-head"), lr(x - 1.0, y - 2.0, x + 1.0, y + 5.0), &RectStyle::fill(fade(ink.accent)));
        }
    }

    fn knob(&self, b: &mut SceneBuilder) {
        let Some((_, tl)) = self.laid.find(Ctl::Timeline) else { return };
        let tl = tl.rect;
        let (_, _, _, _, _, kx) = self.geometry(tl);
        let kx = (kx * self.s).round() / self.s;
        let rect = Rect::new(tl.x0 + kx - KW / 2.0, tl.y0 + 11.0, tl.x0 + kx + KW / 2.0, tl.y0 + 37.0);
        self.lens(b, Key::of("knob"), self.r(rect), 13.0 * self.s, Face::Tint, true, 1.0, self.face_shadow(Face::Tint, false), self.look.frosted());
        let d = timeline::date_at(self.state.view.playhead);
        let ink: Color = self.look.glass.face(LensFaceRole::Tint).ink.into();
        let day = format!("{} {}", d.day, timeline::MONTHS[d.month0]);
        let year = d.year.to_string();
        let (bold, light) = (Font::new(12.0, 600).tracked(-0.01).tabular(), Font::new(12.0, 500).tabular());
        let (sb, sl) = (self.text.shape(&day, &bold.style(self.s), None), self.text.shape(&year, &light.style(self.s), None));
        let r = self.r(rect);
        let total = sb.width + 5.0 * self.s + sl.width;
        let x = ((r.x0 + r.x1 - total) * 0.5).round();
        let baseline = ((r.y0 + r.y1) * 0.5 + (sb.ascent - sb.descent) * 0.5).round();
        b.text(Key::of("knob-day"), Point::new(x, baseline), &sb, ink);
        b.text(Key::of("knob-year"), Point::new((x + sb.width + 5.0 * self.s).round(), baseline), &sl, ink.with_alpha(0.62));
    }
}

pub fn knob_rect(laid: &Laid, view: &View) -> Rect {
    let tl = laid.rect_of(Ctl::Timeline);
    let inner = tl.width() - 2.0 * PAD;
    let px = PAD + ((view.playhead - view.from) / view.span()) as f32 * inner;
    let kx = px.clamp(KW / 2.0 + 2.0, tl.width() - KW / 2.0 - 2.0);
    Rect::new(tl.x0 + kx - KW / 2.0, tl.y0 + 11.0, tl.x0 + kx + KW / 2.0, tl.y0 + 37.0)
}

pub fn hit(laid: &Laid, p: Point) -> Option<Ctl> {
    laid.controls().rev().find(|&(_, _, skin, r)| {
        let radius = skin.radius.min(r.width().min(r.height()) * 0.5);
        let (cx, cy) = ((r.x0 + r.x1) * 0.5, (r.y0 + r.y1) * 0.5);
        let (qx, qy) = ((p.x - cx).abs() - (r.width() * 0.5 - radius), (p.y - cy).abs() - (r.height() * 0.5 - radius));
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius <= 0.0
    })
    .map(|(_, c, _, _)| c)
}
