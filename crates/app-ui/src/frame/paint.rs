use std::sync::Arc;

use scene_controls::Kind as Button;
use scene_controls::paint::{Live, button_face};
use scene_marks::{ArtSize, Build, ClipId, Color, Key, Point, Rect, RectStyle, Shadow, ShapedText, SlotId, Transform};
use scene_style::{ChromeStyle, ColourRole, GlassSurface, GlassTier, ShadowLayer, TypeRole};
use widget_core::Ctx;
use widget_core::out::Out;

use super::layout::{Hover, Ink, Kind, Laid, Placed, Zone};
use super::line::{self, View};
use super::track::{Line, LineLook, LinePaint};
use super::{Ctl, Look, Model, Timeline, half, mid};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Plane {
    SideBack,
    SideTint,
    Side,
    SideGlass,
    Bar,
    BarGlass,
    Top,
}

impl Plane {
    pub const ALL: &'static [Plane] = &[Plane::SideBack, Plane::SideTint, Plane::Side, Plane::SideGlass, Plane::Bar, Plane::BarGlass, Plane::Top];

    pub fn layer(self, floating: bool) -> scene_render::Layer {
        match self {
            Plane::SideBack | Plane::SideTint | Plane::Side | Plane::SideGlass if floating => scene_render::Layer::Overlay,
            Plane::SideBack | Plane::SideTint | Plane::Side | Plane::SideGlass | Plane::Bar => scene_render::Layer::Chrome,
            Plane::BarGlass | Plane::Top => scene_render::Layer::Window,
        }
    }
}

pub struct Painter<'a> {
    pub laid: &'a Laid,
    pub model: &'a Model,
    pub look: &'a Look,
    pub view: Option<View>,
    pub cx: &'a Ctx<'a>,
    pub c: &'a ChromeStyle,
    pub s: f32,
    pub tier: GlassTier,
    pub reduced: bool,
    pub time: f64,
}

fn shadows<const N: usize>(layers: [ShadowLayer; N]) -> [Shadow; N] {
    layers.map(|l| Shadow { dx: l.x, dy: l.y, blur: l.blur, spread: l.spread, color: l.colour.into() })
}

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(f32::from(color.a()) / f32::from(u8::MAX) * opacity)
}

impl Painter<'_> {
    fn r(&self, r: Rect) -> Rect {
        Rect::new(r.x0 * self.s, r.y0 * self.s, r.x1 * self.s, r.y1 * self.s)
    }

    fn divider(&self, b: &mut scene_marks::SceneBuilder, key: Key, r: Rect) {
        b.rect(key, crate::style::divider(self.r(r), self.cx.hairline()), &RectStyle::fill(self.colour(self.c.shell_rule)));
    }

    fn join(&self, b: &mut scene_marks::SceneBuilder, side: Rect) {
        let hairline = self.cx.hairline();
        let side = self.r(side).round();
        let radius = self.c.shell_join_radius * self.s;
        let beyond = radius + hairline;
        let frame = Rect::new(side.x1 - hairline, side.y0, self.laid.size.0 * self.s + beyond, side.y1 + beyond);
        b.rect(Key::of("main-frame"), frame, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(hairline, self.colour(self.c.shell_rule)));
    }

    fn colour(&self, role: ColourRole) -> Color {
        self.cx.ink(role)
    }

    fn kit(&self) -> chrome_controls::scene::Paint<'_> {
        chrome_controls::scene::Paint { c: self.c, tokens: self.cx.tokens, scale: self.s, opacity: 1.0 }
    }

    fn ink(&self, ink: Ink) -> Color {
        match ink {
            Ink::Text => self.colour(self.c.shell_ink),
            Ink::Quiet => self.colour(self.c.shell_quiet_ink),
            Ink::Faint => self.colour(self.c.shell_faint_ink),
            Ink::Tint => self.colour(self.c.primary_ink),
            Ink::Accent => self.colour(self.c.shell_tint_ink),
            Ink::Danger => self.colour(self.c.negative_ink),
            Ink::Notice(crate::components::Severity::Warning) => self.colour(self.c.warning_mark),
            Ink::Notice(crate::components::Severity::Error) => self.colour(self.c.negative_ink),
            Ink::Own(colour) => colour,
        }
    }

    fn owner(&self, placed: &Placed) -> Option<(Ctl, super::layout::Skin, Rect)> {
        let at = placed.owner?;
        match self.laid.items.get(at)?.kind {
            Kind::Control(ctl, skin) => Some((ctl, skin, self.laid.items[at].rect)),
            _ => None,
        }
    }

    fn shape(&self, text: &str, role: TypeRole, width: Option<f32>) -> ShapedText {
        self.cx.shape(text, role, width)
    }

    fn text_in(&self, b: &mut scene_marks::SceneBuilder, key: Key, text: &str, role: TypeRole, rect: Rect, colour: Color) {
        let r = self.r(rect);
        let shaped = self.shape(text, role, Some(r.width() + self.s));
        let baseline = mid(r.y0, r.y1) + half(shaped.ascent - shaped.descent);
        b.text(key, Point::new(r.x0.round(), baseline.round()), &shaped, colour);
    }

    fn plane_of(&self, at: usize) -> Plane {
        let placed = &self.laid.items[at];
        let mut up = Some(at);
        let mut raised = false;
        while let Some(k) = up {
            match &self.laid.items[k].kind {
                Kind::Control(Ctl::Play, _) => return Plane::Top,
                Kind::Control(_, skin) if skin.button.is_some() => raised = true,
                Kind::Joined | Kind::Split | Kind::Brand(_) => raised = true,
                _ => {}
            }
            up = self.laid.items[k].parent;
        }
        match placed.zone {
            Zone::Side if raised => Plane::SideGlass,
            Zone::Side => Plane::Side,
            Zone::Bar | Zone::Caption if raised => Plane::BarGlass,
            Zone::Bar | Zone::Caption => Plane::Bar,
        }
    }

    fn line_dim(&self) -> f32 {
        let dim = self.model.timeline.as_ref().map_or(0.0, |timeline| timeline.dim);
        1.0 - (1.0 - self.c.line_edit_opacity) * dim
    }

    fn line_paint(&self) -> LinePaint<'_> {
        LinePaint { cx: self.cx, c: self.c, s: self.s, dim: self.line_dim(), opacity: 1.0, clip: ClipId::WIDGET }
    }

    fn line(&self, timeline: &Timeline) -> Line {
        let lit = |ctl: Option<Ctl>| ctl == Some(Ctl::Date);
        let look = LineLook { hover: self.look.line_hover, scrubbing: self.look.scrubbing, hovered: lit(self.look.hovered), pressed: lit(self.look.pressed), ring: lit(self.look.focused) || self.look.focused == Some(Ctl::Timeline), trimming: None };
        Line { timeline: timeline.clone(), view: self.view.unwrap_or_else(|| View::whole(timeline.extent)), look }
    }

    fn dimmed_with_line(&self, at: usize) -> bool {
        let mut up = Some(at);
        let mut in_line = false;
        while let Some(k) = up {
            match self.laid.items[k].kind {
                Kind::Joined => return false,
                Kind::Region(super::layout::Region::Line) => in_line = true,
                _ => {}
            }
            up = self.laid.items[k].parent;
        }
        in_line
    }

    fn in_actions(&self, at: usize) -> bool {
        let mut up = Some(at);
        while let Some(k) = up {
            if self.laid.items[k].kind == Kind::Region(super::layout::Region::Actions) {
                return true;
            }
            up = self.laid.items[k].parent;
        }
        false
    }

    fn hidden(&self, placed: &Placed) -> bool {
        let Some(at) = placed.owner else { return false };
        let Kind::Hidden(ctl) = self.laid.items[at].kind else { return false };
        let row = match ctl {
            Ctl::Close(row) | Ctl::Pin(row) => Some(Ctl::Line(row)),
            _ => None,
        };
        let shown = [Some(ctl), row].into_iter().flatten().any(|lit| self.look.hovered == Some(lit) || self.look.focused == Some(lit));
        !shown
    }

    fn item(&self, out: &mut Out<()>, at: usize, placed: &Placed) {
        if self.hidden(placed) {
            return;
        }
        let key = Key::of(("frame", self.laid.outgoing, at, std::mem::discriminant(&placed.kind)));
        let owner = self.owner(placed);
        let lit = owner.is_some_and(|(ctl, skin, _)| self.look.hovered == Some(ctl) && matches!(skin.hover, Hover::Glow | Hover::Fill | Hover::Close));
        let closing = owner.is_some_and(|(ctl, skin, _)| self.look.hovered == Some(ctl) && skin.hover == Hover::Close);
        let dim = owner.is_some_and(|(ctl, ..)| !self.model.enabled(ctl));
        let line = if self.dimmed_with_line(at) { self.line_dim() } else { 1.0 };
        let clip = placed.clip.map(|clip| out.b.clip(self.r(clip)));
        if let Some(clip) = clip {
            out.b.set_clip(clip);
        }
        match &placed.kind {
            Kind::Box | Kind::Region(_) | Kind::Slot(_) | Kind::Span => {}
            Kind::Rail { scroll, extent } => {
                let rows = self.r(placed.rect);
                let f = &self.cx.styles.frame;
                if let Some((track, thumb)) = widget_core::list::rail(rows, (scroll * self.s, rows.height(), extent * self.s), f) {
                    let radius = half(f.rail_width);
                    out.b.rect(key.child("track"), track, &RectStyle::fill(self.colour(f.rail_track)).radius(radius));
                    out.b.rect(key.child("thumb"), thumb, &RectStyle::fill(self.colour(f.rail_mark)).radius(radius));
                }
            }
            Kind::Step(k) => {
                if let Some(steps) = self.model.bar.transport.as_ref().map(|transport| &transport.steps) {
                    self.step(&mut out.b, key, placed.rect, *k, steps);
                }
            }
            Kind::Control(Ctl::Scrim, _) => {}
            Kind::Joined | Kind::Split => {
                let r = self.r(placed.rect);
                let (kind, radius) = if placed.kind == Kind::Split {
                    (Button::Primary, self.c.bar_chip_radius)
                } else {
                    (Button::Secondary, self.c.bar_chip_radius + self.c.bar_joined_pad)
                };
                button_face(&mut out.b, &self.kit(), key, r, (radius * self.s).min(half(r.height())), kind, Live::default());
            }
            Kind::Dot(dot) => {
                let r = self.r(placed.rect);
                let fill = match dot {
                    super::Dot::Busy => self.ink(Ink::Quiet),
                    super::Dot::Refused => self.colour(self.c.negative_ink),
                    super::Dot::Unsaved => self.ink(Ink::Accent),
                };
                out.b.rect(key, r, &RectStyle::fill(fill).radius(half(r.height())));
            }
            Kind::Hidden(ctl) => {
                let shown = self.look.hovered == Some(*ctl) || self.look.focused == Some(*ctl);
                if shown {
                    let (rect, radius) = (self.r(placed.rect), half(placed.rect.height()) * self.s);
                    out.b.rect(key, rect, &RectStyle::fill(self.colour(self.c.shell_hover_ground)).radius(radius));
                    if self.look.focused == Some(*ctl) {
                        chrome_controls::scene::ring(&mut out.b, &self.kit(), key, rect, radius, placed.clip.is_some());
                    }
                }
            }
            Kind::Control(ctl, skin) => self.control(out, key, at, *ctl, *skin, placed),
            Kind::Brand(art) => {
                if self.c.show_side_brand_tile {
                    let r = self.r(placed.rect);
                    match art {
                        Some(art) => out.b.art(key, r, *art, self.c.side_brand_tile_radius * self.s, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX)),
                        None => button_face(&mut out.b, &self.kit(), key, r, self.c.side_brand_tile_radius * self.s, Button::Primary, Live::default()),
                    }
                }
            }
            Kind::Text { text, role, ink } => {
                let colour = match (closing, lit, ink) {
                    (true, ..) => self.colour(self.c.shell_close_tint),
                    (false, true, Ink::Quiet) => self.ink(Ink::Text),
                    _ => self.ink(*ink),
                };
                let colour = faded(if dim { faded(colour, self.c.disabled_opacity) } else { colour }, line);
                match (owner.map(|(ctl, ..)| ctl), self.model.bar.transport.as_ref().and_then(|t| t.speed_was.as_ref())) {
                    (Some(Ctl::Speed), Some((was, gone))) => {
                        let (now, then) = (super::speed_parts(self.model.bar.transport.as_ref().map_or("", |t| t.speed.as_str())), super::speed_parts(was));
                        let was = if text == now.0 { then.0 } else { then.1 };
                        self.text_in(&mut out.b, key.child("was"), was, *role, placed.rect, faded(colour, *gone));
                        self.text_in(&mut out.b, key, text, *role, placed.rect, faded(colour, 1.0 - gone));
                    }
                    _ => self.text_in(&mut out.b, key, text, *role, placed.rect, colour),
                }
            }
            Kind::Upgrade(progress) => {
                let track = self.r(placed.rect);
                let radius = half(track.height());
                out.b.rect(key.child("track"), track, &RectStyle::fill(self.colour(self.c.shell_track)).radius(radius));
                let (left, width) = match progress {
                    Some(fraction) => (track.x0, track.width() * fraction),
                    None => {
                        let period = widget_core::pose::seconds(self.cx.styles.frame.busy_period_ms);
                        let width = half(track.width());
                        let offset = if self.reduced || period <= 0.0 {
                            half(width)
                        } else {
                            half(width * (1.0 - (self.time as f32 * std::f32::consts::TAU / period).cos()))
                        };
                        (track.x0 + offset, width)
                    }
                };
                if width > 0.0 {
                    let fill = Rect::from_size(left, track.y0, width, track.height());
                    out.b.rect(key, fill, &RectStyle::fill(self.colour(self.c.shell_accent_tint)).radius(radius.min(half(width))));
                }
            }
            Kind::Ring(progress) => {
                let r = self.r(placed.rect);
                let stroke = self.c.bar_ring_stroke * self.s;
                let outer = half(r.width().min(r.height()));
                let centre = Point::new(mid(r.x0, r.x1), mid(r.y0, r.y1));
                let radii = ((outer - stroke).max(0.0), outer);
                out.b.sector(key.child("track"), centre, radii, (0.0, std::f32::consts::TAU), 0.0, self.colour(self.c.shell_track));
                let start = -std::f32::consts::FRAC_PI_2;
                out.b.sector(key, centre, radii, (start, start + std::f32::consts::TAU * progress.clamp(0.0, 1.0)), 0.0, self.colour(self.c.shell_accent_tint));
            }
            Kind::Icon { icon, ink, turn } => {
                let colour = match (closing, lit, ink) {
                    (true, ..) => self.colour(self.c.shell_close_tint),
                    (false, true, Ink::Quiet) => self.ink(Ink::Text),
                    _ => self.ink(*ink),
                };
                let colour = faded(if dim { faded(colour, self.c.disabled_opacity) } else { colour }, line);
                let mut frame = self.r(placed.rect);
                if !self.reduced && owner.is_some_and(|(ctl, skin, _)| skin.press && self.look.pressed == Some(ctl) && self.model.enabled(ctl)) {
                    let scale = self.cx.tokens.lens.hover.press_scale;
                    frame = frame.centred(frame.width() * scale, frame.height() * scale);
                }
                let icon = if *turn && *icon == widget_core::icons::Icon::ChevronDown { widget_core::icons::Icon::ChevronRight } else { *icon };
                match (owner.map(|(ctl, ..)| ctl), self.model.bar.transport.as_ref()) {
                    (Some(Ctl::Play), Some(transport)) if matches!(icon, widget_core::icons::Icon::Play | widget_core::icons::Icon::Pause) => {
                        let paused = transport.paused_by.clamp(0.0, 1.0);
                        if paused < 1.0 {
                            widget_core::icons::draw(out, key.child("play"), frame, widget_core::icons::Icon::Play, faded(colour, 1.0 - paused));
                        }
                        if paused > 0.0 {
                            widget_core::icons::draw(out, key.child("pause"), frame, widget_core::icons::Icon::Pause, faded(colour, paused));
                        }
                    }
                    _ => widget_core::icons::draw(out, key, frame, icon, colour),
                }
            }
            Kind::Art { art } => {
                let r = self.r(placed.rect);
                widget_core::art::flag(out, key, r, art, self.cx);
            }
            Kind::Rule => {
                if self.c.show_side_rule {
                    self.divider(&mut out.b, key, placed.rect);
                }
            }
        }
        if clip.is_some() {
            out.b.set_clip(ClipId::WIDGET);
        }
    }

    fn control(&self, out: &mut Out<()>, key: Key, at: usize, ctl: Ctl, skin: super::layout::Skin, placed: &Placed) {
        let rect = self.r(placed.rect);
        let radius = skin.radius * self.s;
        let enabled = self.model.enabled(ctl);
        let phase = self.look.glow_of(ctl);
        let hover = self.cx.tokens.motion.hover;
        let amount = if phase > 0.0 && phase < 1.0 { hover.progress(phase * hover.seconds()) } else { phase };
        if let Some(icon) = skin.step {
            let live = chrome_controls::scene::Live { hovered: self.look.hovered == Some(ctl), hover_amount: Some(amount), pressed: self.look.pressed == Some(ctl), ring: self.look.focused == Some(ctl), held: !enabled };
            let kit = self.kit();
            let side = rect.height().min(rect.width());
            chrome_controls::scene::icon_face(&mut out.b, &kit, key, rect, half(side), false, live);
            let glyph = side.min(chrome_controls::metrics::zoom(self.c).glyph * self.s);
            let ink = kit.ink(chrome_controls::scene::icon_ink(self.c, false, live));
            widget_core::icons::draw(out, key.child("glyph"), rect.centred(glyph, glyph), icon, if live.held { faded(ink, self.c.disabled_opacity) } else { ink });
            return;
        }
        if let Some(kind) = skin.button {
            let live = Live { hovered: self.look.hovered == Some(ctl), hover_amount: Some(amount), pressed: self.look.pressed == Some(ctl), held: !enabled, ring: false };
            button_face(&mut out.b, &self.kit(), key, rect, radius, kind, live);
        } else if skin.tint {
            if matches!(ctl, Ctl::Line(_)) {
                out.b.rect(key, rect, &RectStyle::fill(self.colour(self.c.side_hover_band)).radius(radius));
            } else {
                self.nav_selection(&mut out.b, key, rect);
            }
        } else if enabled {
            let fill = match skin.hover {
                Hover::Glow if amount > 0.0 => Some(faded(self.colour(self.c.side_hover_band), amount)),
                Hover::Fill if self.look.pressed == Some(ctl) => Some(self.colour(self.c.shell_press_ground)),
                Hover::Fill if self.speed_open(ctl) => Some(self.colour(self.c.shell_hover_ground)),
                Hover::Fill if amount > 0.0 => Some(faded(self.colour(self.c.shell_hover_ground), amount)),
                Hover::Close if self.look.hovered == Some(ctl) => Some(self.colour(self.c.shell_close_ground)),
                _ => None,
            };
            if let Some(fill) = fill {
                let fill = if self.dimmed_with_line(at) { faded(fill, self.line_dim()) } else { fill };
                out.b.rect(key, rect, &RectStyle::fill(fill).radius(radius));
            }
        }
        let selected = match (ctl, &self.model.bar.tools) {
            (Ctl::Tool(tool), Some(tools)) => tools.selected(tool),
            _ => false,
        };
        if selected {
            out.b.rect(key.child("selected"), rect, &RectStyle::fill(self.colour(self.c.shell_tint_band)).radius(radius));
        }
        if (ctl == Ctl::Steps
            && self.model.bar.transport.as_ref().is_some_and(|transport| transport.steps.missing.is_some()))
            || super::cue(self.model, self.laid, ctl).is_some()
        {
            let (size, ring) = (self.c.speed_dot_size * self.s, self.c.speed_dot_ring * self.s);
            let dot = Rect::new(rect.x1 - size, rect.y0, rect.x1, rect.y0 + size);
            let ringed = Rect::new(dot.x0 - ring, dot.y0 - ring, dot.x1 + ring, dot.y1 + ring);
            out.b.rect(key.child("dot-ring"), ringed, &RectStyle::fill(self.colour(ColourRole::GlassChromeFlat)).radius(half(ringed.height())));
            out.b.rect(key.child("dot"), dot, &RectStyle::fill(self.colour(self.c.speed_dot_mark)).radius(half(size)));
        }
        if self.look.focused == Some(ctl) && !matches!(ctl, Ctl::Timeline | Ctl::Search) {
            let edged = placed.clip.is_some() || matches!(ctl, Ctl::Minimise | Ctl::Maximise | Ctl::CloseWindow);
            chrome_controls::scene::ring(&mut out.b, &self.kit(), key, rect, radius, edged);
        }
        if ctl == Ctl::Search {
            let ground = if self.look.focused == Some(ctl) || self.look.hovered == Some(ctl) { self.c.shell_hover_ground } else { self.c.shell_pill_ground };
            out.b.rect(key, rect, &RectStyle::fill(self.colour(ground)).radius(radius));
            if self.look.focused == Some(ctl) {
                chrome_controls::scene::ring(&mut out.b, &self.kit(), key, rect, radius, true);
            }
        }
    }

    fn step(&self, b: &mut scene_marks::SceneBuilder, key: Key, column: Rect, k: u8, steps: &super::Steps) {
        let c = self.c;
        let hover = self.look.step_hover.filter(|_| self.look.hovered == Some(Ctl::Steps) || self.look.pressed == Some(Ctl::Steps));
        let pressed = hover == Some(k) && self.look.pressed == Some(Ctl::Steps);
        let r = self.r(column);
        if hover == Some(k) {
            let ground = if pressed { c.shell_press_ground } else { c.button_hover_band };
            b.rect(key.child("column"), r, &RectStyle::fill(self.colour(ground)).radius(c.speed_column_radius * self.s));
        }
        let height = c.speed_step_height * if pressed && !self.reduced { c.speed_press_scale_ratio } else { 1.0 };
        let (cx, cy) = (mid(column.x0, column.x1), mid(column.y0, column.y1));
        let bar = self.r(Rect::new(cx - half(c.speed_step_width), cy - half(height), cx + half(c.speed_step_width), cy + half(height)));
        let radius = c.speed_step_radius * self.s;
        let filled = (steps.filled - f32::from(k - 1)).clamp(0.0, 1.0);
        b.rect(key.child("off"), bar, &RectStyle::fill(self.colour(c.speed_step_track)).radius(radius));
        let on = self.colour(c.speed_step_on_mark);
        if hover.is_some_and(|at| at >= k) && filled < 1.0 {
            b.rect(key.child("preview"), bar, &RectStyle::fill(faded(on, c.speed_preview_opacity)).radius(radius));
        }
        if filled > 0.0 {
            b.rect(key.child("on"), bar, &RectStyle::fill(faded(on, filled)).radius(radius));
        }
    }

    fn speed_open(&self, ctl: Ctl) -> bool {
        ctl == Ctl::Speed && self.model.bar.transport.as_ref().is_some_and(|t| t.speed_open)
    }

    fn zoom_label(&self, out: &mut Out<()>) {
        let (Some(timeline), Some(placed)) = (&self.model.timeline, self.laid.items.iter().find(|p| p.kind == Kind::Span)) else { return };
        let view = self.view.unwrap_or_else(|| View::whole(timeline.extent));
        let ink = faded(self.ink(Ink::Quiet), self.line_dim());
        let r = self.r(placed.rect);
        let label = self.shape(&line::span_label(view.span()), self.c.side_tally_font, Some(r.width()));
        let x = r.centre().x - half(label.width);
        let baseline = r.centre().y + half(label.ascent - label.descent);
        out.b.text(Key::of("zoom-label"), Point::new(x.round(), baseline.round()), &label, ink);
    }

    fn nav_selection(&self, b: &mut scene_marks::SceneBuilder, key: Key, rect: Rect) {
        b.rect(key, rect, &RectStyle::fill(self.colour(self.c.shell_tint_band)).radius(self.c.nav_item_radius * self.s));
    }

    fn tint_rect(&self) -> Option<(Rect, Rect)> {
        if let (Some(at), Some((region, clip, offset))) = (self.model.side.as_ref().and_then(|s| s.tint_at), self.laid.pages_clip) {
            let step = self.c.nav_child_height + self.c.side_nav_gap;
            let y = region.y0 + self.c.nav_children_pad_top + at * step - offset;
            return Some((Rect::new(region.x0, y, region.x1, y + self.c.nav_child_height), clip));
        }
        self.laid.tint
    }

    pub fn build(&self, plane: Plane) -> (Build, Vec<(Arc<str>, ArtSize)>) {
        let mut out: Out<()> = Out::new();
        if plane == Plane::SideBack {
            if let Some((scrim, shown)) = self.laid.scrim {
                out.b.rect(Key::of("scrim"), self.r(scrim), &RectStyle::fill(faded(self.colour(self.c.scrim_light_band), shown)));
            }
            if self.laid.floating()
                && let Some(side) = self.laid.side
            {
                for (k, layer) in shadows(self.cx.tokens.lens.hover.shadow).iter().enumerate() {
                    out.b.shadow(Key::of(("side-lift", k)), self.r(side), 0.0, layer);
                }
                let material = self.cx.tokens.material(GlassSurface::Chrome);
                out.b.glass_surface(Key::of("peek"), self.r(side), &material);
            } else if let Some(side) = self.laid.side {
                let chrome = self.cx.tokens.glass(GlassTier::Solid, GlassSurface::Chrome);
                out.b.rect(Key::of("sidebar"), self.r(side), &RectStyle::fill(chrome.tint.into()));
            }
            let (build, picture) = out.finish();
            return (build, picture.wants.art);
        }
        if plane == Plane::SideTint {
            if let Some((tint, clip)) = self.tint_rect() {
                let clip = out.b.clip(self.r(clip));
                out.b.set_clip(clip);
                self.nav_selection(&mut out.b, Key::of("page-tint"), self.r(tint));
                out.b.set_clip(ClipId::WIDGET);
            }
            let (build, picture) = out.finish();
            return (build, picture.wants.art);
        }
        self.items(&mut out, plane);
        if let Some(was) = self.model.bar.actions_was.filter(|_| !self.laid.leaving.is_empty()) {
            let laid = Laid { items: self.laid.leaving.clone(), outgoing: true, ..Laid::default() };
            let mut model = self.model.clone();
            model.bar.page_actions = was;
            model.bar.actions_shown = 1.0 - self.model.bar.actions_shown;
            model.bar.actions_was = None;
            let look = Look::default();
            Painter { laid: &laid, model: &model, look: &look, ..*self }.items(&mut out, plane);
        }
        match plane {
            Plane::Bar => {
                if let Some(side) = self.laid.side.filter(|_| !self.laid.floating()) {
                    self.join(&mut out.b, side);
                } else if let Some(rule) = self.laid.rule {
                    self.divider(&mut out.b, Key::of("main-rule"), rule);
                }
                if let (Some(timeline), Some(rect)) = (&self.model.timeline, self.laid.line) {
                    self.line_paint().track(&mut out, &self.line(timeline), rect);
                } else if let Some(rect) = self.laid.line {
                    let c = self.c;
                    let y = rect.y0 + c.line_base_y;
                    let h = half(c.line_track_height);
                    let track = Rect::new(rect.x0 + c.line_pad, y - h, (rect.x1 - c.line_pad).max(rect.x0 + c.line_pad), y + h);
                    out.b.rect(Key::of("empty track"), self.r(track), &RectStyle::fill(self.colour(c.shell_track)).radius(h * self.s));
                }
                self.zoom_label(&mut out);
                self.rail(&mut out);
            }
            Plane::BarGlass => {
                if let (Some(timeline), Some(rect)) = (&self.model.timeline, self.laid.line) {
                    self.line_paint().knob(&mut out, &self.line(timeline), rect);
                }
            }
            _ => {}
        }
        let (build, picture) = out.finish();
        (build, picture.wants.art)
    }

    fn items(&self, out: &mut Out<()>, plane: Plane) {
        let shown = self.model.bar.actions_shown.clamp(0.0, 1.0);
        let fading = (shown < 1.0).then(|| out.b.slot(Key::of(("frame actions", self.laid.outgoing)), Transform { opacity: shown, ..Transform::IDENTITY }));
        for (at, placed) in self.laid.items.iter().enumerate() {
            if self.plane_of(at) != plane {
                continue;
            }
            let slot = fading.filter(|_| self.in_actions(at));
            if let Some(slot) = slot {
                out.b.set_slot(slot);
            }
            self.item(out, at, placed);
            if slot.is_some() {
                out.b.set_slot(SlotId::NONE);
            }
        }
    }

    fn rail(&self, out: &mut Out<()>) {
        let Some(rect) = super::layout::rail(self.laid, self.c.rail_width) else { return };
        let stroke = if self.look.focused == Some(Ctl::Rail) {
            self.c.rail_focus_stroke
        } else if self.look.hovered == Some(Ctl::Rail) || self.look.pressed == Some(Ctl::Rail) {
            self.c.control_stroke
        } else {
            return;
        };
        let line = Rect::new(rect.x1 - stroke, rect.y0, rect.x1, rect.y1);
        out.b.rect(Key::of("rail"), self.r(line), &RectStyle::fill(self.colour(self.c.shell_focus_tint)));
    }

}
