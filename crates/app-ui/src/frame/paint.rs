use std::sync::Arc;

use scene_controls::Kind as Button;
use scene_controls::paint::{Live, button_face};
use scene_marks::{ArtSize, Build, ClipId, Color, Hatch, Key, Point, Rect, RectStyle, Shadow, ShapedText, SlotId, Transform};
use scene_style::{ChromeStyle, ColourRole, GlassSurface, GlassTier, ShadowLayer, TypeRole};
use widget_core::Ctx;
use widget_core::date::Part;
use widget_core::out::Out;

use super::layout::{Hover, Ink, Kind, Laid, Placed, Zone};
use super::line::{self, Scale, View};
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

#[derive(Clone, Copy)]
struct Pose {
    centre: Point,
    scale: f32,
}

impl Pose {
    const REST: Pose = Pose { centre: Point { x: 0.0, y: 0.0 }, scale: 1.0 };

    fn point(&self, p: Point) -> Point {
        Point::new(self.centre.x + (p.x - self.centre.x) * self.scale, self.centre.y + (p.y - self.centre.y) * self.scale)
    }

    fn rect(&self, r: Rect) -> Rect {
        let (a, b) = (self.point(Point::new(r.x0, r.y0)), self.point(Point::new(r.x1, r.y1)));
        Rect::new(a.x, a.y, b.x, b.y)
    }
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

    fn join(&self, b: &mut scene_marks::SceneBuilder, rule: Rect, edge: Rect) {
        let hairline = self.cx.hairline();
        let (top, left) = (crate::style::divider(self.r(rule), hairline), crate::style::divider(self.r(edge), hairline));
        let radius = self.c.shell_join_radius * self.s;
        let beyond = radius + hairline;
        let frame = Rect::new(left.x0, top.y0, top.x1 + beyond, left.y1 + beyond);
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

    fn pose(&self, placed: &Placed) -> Pose {
        let Some((ctl, skin, rect)) = self.owner(placed) else { return Pose::REST };
        let c = self.r(rect).centre();
        let centre = Point::new(c.x, c.y);
        if skin.press && self.look.pressed == Some(ctl) && self.model.enabled(ctl) {
            return Pose { centre, scale: self.cx.tokens.lens.hover.press_scale };
        }
        Pose::REST
    }

    fn shape(&self, text: &str, role: TypeRole, width: Option<f32>) -> ShapedText {
        self.cx.shape(text, role, width)
    }

    fn text_in(&self, b: &mut scene_marks::SceneBuilder, key: Key, text: &str, role: TypeRole, rect: Rect, pose: Pose, colour: Color) {
        let r = self.r(rect);
        let shaped = self.shape(text, role, Some(r.width() + self.s));
        let baseline = mid(r.y0, r.y1) + half(shaped.ascent - shaped.descent);
        b.text(key, pose.point(Point::new(r.x0.round(), baseline.round())), &shaped, colour);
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
        let pose = self.pose(placed);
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
            Kind::Control(ctl, skin) => self.control(out, key, at, *ctl, *skin, placed, pose),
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
                let colour = if closing { self.colour(self.c.shell_close_tint) } else { self.ink(*ink) };
                let colour = faded(if dim { faded(colour, self.c.disabled_opacity) } else { colour }, line);
                match (owner.map(|(ctl, ..)| ctl), self.model.bar.transport.as_ref().and_then(|t| t.speed_was.as_ref())) {
                    (Some(Ctl::Speed), Some((was, gone))) => {
                        let (now, then) = (super::speed_parts(self.model.bar.transport.as_ref().map_or("", |t| t.speed.as_str())), super::speed_parts(was));
                        let was = if text == now.0 { then.0 } else { then.1 };
                        self.text_in(&mut out.b, key.child("was"), was, *role, placed.rect, pose, faded(colour, *gone));
                        self.text_in(&mut out.b, key, text, *role, placed.rect, pose, faded(colour, 1.0 - gone));
                    }
                    _ => self.text_in(&mut out.b, key, text, *role, placed.rect, pose, colour),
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
                let frame = pose.rect(self.r(placed.rect));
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
                let r = pose.rect(self.r(placed.rect));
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

    #[expect(clippy::too_many_arguments, reason = "a control's ground needs its key, index, skin, placement and pose")]
    fn control(&self, out: &mut Out<()>, key: Key, at: usize, ctl: Ctl, skin: super::layout::Skin, placed: &Placed, pose: Pose) {
        let rect = self.r(placed.rect);
        let radius = skin.radius * self.s;
        let enabled = self.model.enabled(ctl);
        if let Some(icon) = skin.step {
            let live = chrome_controls::scene::Live { hovered: self.look.hovered == Some(ctl), pressed: self.look.pressed == Some(ctl), ring: self.look.focused == Some(ctl), held: !enabled };
            let kit = self.kit();
            let side = rect.height().min(rect.width());
            chrome_controls::scene::icon_face(&mut out.b, &kit, key, rect, half(side), false, live);
            let glyph = side.min(chrome_controls::metrics::zoom(self.c).glyph * self.s);
            let ink = kit.ink(chrome_controls::scene::icon_ink(self.c, false, live));
            widget_core::icons::draw(out, key.child("glyph"), rect.centred(glyph, glyph), icon, if live.held { faded(ink, self.c.disabled_opacity) } else { ink });
            return;
        }
        if let Some(kind) = skin.button {
            let live = Live { hovered: self.look.hovered == Some(ctl), pressed: self.look.pressed == Some(ctl), held: !enabled, ring: false };
            button_face(&mut out.b, &self.kit(), key, pose.rect(rect), radius * pose.scale, kind, live);
        } else if skin.tint {
            out.b.rect(key, rect, &RectStyle::fill(self.colour(self.c.shell_tint_band)).radius(radius));
        } else if enabled {
            let fill = match skin.hover {
                Hover::Glow => {
                    let amount = self.look.glow_of(ctl);
                    (amount > 0.0).then(|| faded(self.colour(self.c.side_hover_band), amount))
                }
                Hover::Fill if self.look.pressed == Some(ctl) => Some(self.colour(self.c.shell_press_ground)),
                Hover::Fill if self.look.hovered == Some(ctl) || self.speed_open(ctl) => Some(self.colour(self.c.shell_hover_ground)),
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
            out.b.rect(key.child("selected"), rect, &RectStyle::fill(self.colour(self.c.range_band)).radius(radius));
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
        let height = c.speed_step_height * if pressed { c.speed_press_scale_ratio } else { 1.0 };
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

    fn tint_rect(&self) -> Option<(Rect, Rect)> {
        if let (Some(at), Some((region, clip, offset))) = (self.model.side.as_ref().and_then(|s| s.tint_at), self.laid.pages_clip) {
            let step = self.c.nav_child_height + self.c.side_nav_gap;
            let x = region.x0 + self.c.nav_child_indent;
            let y = region.y0 + self.c.nav_children_pad_top + at * step - offset;
            return Some((Rect::new(x, y, region.x1, y + self.c.nav_child_height), clip));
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
                out.b.rect(Key::of("page-tint"), self.r(tint), &RectStyle::fill(self.colour(self.c.shell_tint_band)).radius(self.c.nav_item_radius * self.s));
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
                match (self.laid.rule, self.laid.edge) {
                    (Some(rule), Some(edge)) => self.join(&mut out.b, rule, edge),
                    (rule, edge) => {
                        for (name, line) in [("main-rule", rule), ("side-edge", edge)] {
                            if let Some(line) = line {
                                self.divider(&mut out.b, Key::of(name), line);
                            }
                        }
                    }
                }
                if let (Some(timeline), Some(rect)) = (&self.model.timeline, self.laid.line) {
                    self.track(&mut out, timeline, rect);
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
                    self.knob(&mut out, timeline, rect);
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

    fn track(&self, out: &mut Out<()>, timeline: &Timeline, tl: Rect) {
        let c = self.c;
        let view = self.view.unwrap_or_else(|| View::whole(timeline.extent));
        let geometry = Geometry::of(c, tl, view, timeline.drawn);
        let lr = |x0: f32, y0: f32, x1: f32, y1: f32| self.r(Rect::new(tl.x0 + x0, tl.y0 + y0, tl.x0 + x1, tl.y0 + y1));
        let snap = |x: f32| (x * self.s).round() / self.s;
        let base = c.line_base_y;
        let (left, right, px) = (geometry.left, geometry.right, geometry.playhead);
        let scale = geometry.scale;
        let dim = self.line_dim();
        let (quiet, faint, track) = (faded(self.ink(Ink::Quiet), dim), faded(self.ink(Ink::Faint), dim), faded(self.colour(c.shell_track), dim));
        let load = faded(self.colour(c.line_load_dot_ink), dim);
        let thin = half(c.line_track_height);
        let mut spans: Vec<(f32, f32)> = Vec::new();
        let mut from = left;
        let mut gaps: Vec<(f32, f32)> = timeline.gaps.iter().map(|&(a, z)| (scale.x(a), scale.x(z))).filter(|&(a, z)| z >= left && a <= right).collect();
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(g0, g1) in &gaps {
            spans.push((from, g0 - c.line_gap_clear));
            from = g1 + c.line_gap_clear;
        }
        spans.push((from, right));
        let played = faded(self.colour(c.shell_accent_tint), c.line_played_opacity * dim);
        for (k, &(a, z)) in spans.iter().enumerate() {
            for (layer, (end, colour)) in [(z, track), (z.min(px), played)].into_iter().enumerate() {
                let (x0, x1) = (a.max(left), end.min(right));
                if x1 - x0 > 0.0 {
                    out.b.rect(Key::of(("bar", k, layer)), lr(x0, base - thin, x1, base + thin), &RectStyle::fill(colour).radius(thin * self.s));
                }
            }
        }
        let gap_half = half(c.line_gap_height);
        for (k, &(g0, g1)) in gaps.iter().enumerate() {
            let (h0, h1) = (g0.max(left), g1.min(right).max(g0.max(left) + c.line_mark_width));
            out.b.hatch(
                Key::of(("gap", k)),
                lr(h0, base - gap_half, h1, base + gap_half),
                &Hatch { pitch: c.line_hatch_pitch * self.s, width: c.line_hatch_stroke * self.s, radius: c.line_hatch_radius * self.s, line: self.colour(c.shell_hatch), ground: Color::TRANSPARENT },
            );
        }
        let dot = half(c.line_load_dot_size);
        for (k, (at, _)) in timeline.loads.iter().enumerate() {
            let x = snap(scale.x(*at));
            if x < left || x > right {
                continue;
            }
            let y = base - c.line_load_dot_rise;
            out.b.rect(Key::of(("load", k)), lr(x - dot, y - dot, x + dot, y + dot), &RectStyle::fill(load).radius(dot * self.s));
        }
        let ticks = out.b.clip(lr(left - 1.0, 0.0, right + 1.0, c.line_height - c.line_strip_inset - c.line_strip_height));
        out.b.set_clip(ticks);
        let axis = &self.cx.styles.date_axis;
        let ladder = widget_core::date_axis::ladder(axis);
        let level = scale.label_step(&ladder, axis.tick_gap, |text| self.shape(text, c.line_tick_font, None).width / self.s);
        let month = line::Step::new(line::Unit::Month, 1);
        let (level, parent) = match level.parent(&ladder) {
            Some(parent) => (level, Some(parent)),
            None if level.unit == line::Unit::Day => {
                let wide = self.shape(&line::major(level, view.from), c.line_tick_major_font, None).width / self.s;
                if month.hours() * f64::from(scale.width) / view.span() >= f64::from(wide + axis.tick_gap) { (level, Some(month)) } else { (month, month.parent(&ladder)) }
            }
            None => (level, None),
        };
        let minor = scale.minor_step(level, &ladder, axis.min_mark_spacing);
        let margin = view.span() * f64::from(c.line_edge_ratio);
        let (from, to) = (view.from - margin, view.to + margin);
        let majors = parent.map_or_else(Vec::new, |p| line::boundaries(p, from, to));
        let labels = line::boundaries(level, from, to);
        let minors = minor.map_or_else(Vec::new, |m| line::boundaries(m, from, to));
        let key = |h: f64| h.round() as i64;
        let major_set: std::collections::HashSet<i64> = majors.iter().map(|&h| key(h)).collect();
        let label_set: std::collections::HashSet<i64> = labels.iter().map(|&h| key(h)).collect();
        let in_gap = |h: f64| timeline.gaps.iter().any(|&(a, z)| h > a && h < z);
        let mut n = 0usize;
        let mut tick = |b: &mut scene_marks::SceneBuilder, h: f64, length: f32, (on, off): (f32, f32), width: f32| {
            let x = scale.x(h);
            let played = x <= px;
            let alpha = if played { on } else { off } * if in_gap(h) { c.line_gap_tick_opacity } else { 1.0 };
            let colour = if played { quiet } else { faint };
            let x0 = snap(x) - half(width);
            b.rect(Key::of(("tick", n)), lr(x0, base - c.line_tick_inset - length, x0 + width, base - c.line_tick_inset), &RectStyle::fill(faded(colour, alpha)));
            n += 1;
        };
        for &h in &minors {
            if !label_set.contains(&key(h)) && !major_set.contains(&key(h)) {
                tick(&mut out.b, h, c.line_minor_tick, (c.line_minor_played_opacity, c.line_minor_opacity), c.line_tick_width);
            }
        }
        for &h in &labels {
            if !major_set.contains(&key(h)) {
                tick(&mut out.b, h, c.line_mid_tick, (c.line_mid_played_opacity, c.line_mid_opacity), c.line_tick_width);
            }
        }
        for &h in &majors {
            tick(&mut out.b, h, c.line_major_tick, (c.line_major_played_opacity, c.line_major_opacity), c.line_major_tick_width);
        }
        let mut taken: Vec<(f32, f32)> = Vec::new();
        let mut put = |b: &mut scene_marks::SceneBuilder, text: String, x: f32, major: bool, anchor_left: bool| {
            let role = if major { c.line_tick_major_font } else { c.line_tick_font };
            let shaped = self.shape(&text, role, None);
            let w = shaped.width / self.s;
            let a = (if anchor_left { x } else { x - half(w) }).clamp(left, (right - w).max(left));
            if !taken.iter().all(|&(c0, d0)| a + w < c0 - c.line_label_spacing || a > d0 + c.line_label_spacing) {
                return;
            }
            taken.push((a, a + w));
            let colour = if major && x <= px { quiet } else { faint };
            let o = (tl.x0 + a, tl.y0 + c.line_label_y);
            b.text(Key::of(("label", taken.len())), Point::new((o.0 * self.s).round(), (o.1 * self.s).round()), &shaped, colour);
        };
        for &h in &majors {
            put(&mut out.b, line::major(level, h), scale.x(h), true, false);
        }
        if let Some(p) = parent {
            let before = line::boundaries(p, (view.from - p.hours() * f64::from(c.line_label_reach_ratio)).max(timeline.extent.first), view.from);
            let before = if before.is_empty() { vec![timeline.extent.first] } else { before };
            if let Some(&h) = before.last()
                && scale.x(h) < left + c.line_gap_clear
            {
                put(&mut out.b, line::major(level, h), left, true, true);
            }
        }
        for &h in &labels {
            if !major_set.contains(&key(h)) {
                put(&mut out.b, line::label(level, h), scale.x(h), false, false);
            }
        }
        out.b.set_clip(ClipId::WIDGET);
        let zoomed = ((1.0 - view.span() / timeline.extent.span()) * f64::from(c.line_strip_fade_ratio)).clamp(0.0, 1.0) as f32;
        if c.show_timeline_strip && zoomed > f32::EPSILON {
            let y = c.line_height - c.line_strip_inset;
            let whole = Scale { left, width: right - left, view: View::whole(timeline.extent) };
            out.b.rect(Key::of("strip"), lr(left, y, right, y + c.line_strip_height), &RectStyle::fill(faded(track, zoomed)).radius(c.line_strip_radius * self.s));
            let (a, z) = (whole.x(view.from), whole.x(view.to).max(whole.x(view.from) + c.line_strip_min_width));
            let reach = half(c.line_head_reach);
            out.b.rect(Key::of("strip-view"), lr(a, y - reach, z, y + c.line_strip_height + reach), &RectStyle::fill(faded(faint, zoomed)).radius((half(c.line_strip_height) + reach) * self.s));
            let x = whole.x(timeline.drawn);
            out.b.rect(Key::of("strip-head"), lr(x - half(c.line_head_width), y - c.line_head_reach, x + half(c.line_head_width), y + c.line_strip_height + c.line_head_reach), &RectStyle::fill(faded(self.colour(c.shell_accent_tint), zoomed)));
        }
    }

    fn knob(&self, out: &mut Out<()>, timeline: &Timeline, tl: Rect) {
        let c = self.c;
        let view = self.view.unwrap_or_else(|| View::whole(timeline.extent));
        let geometry = Geometry::of(c, tl, view, timeline.drawn);
        let rect = geometry.knob_rect(c, tl);
        let dim = self.line_dim();
        let live = Live { hovered: self.look.hovered == Some(Ctl::Date), pressed: self.look.pressed == Some(Ctl::Date), ..Live::default() };
        if geometry.on {
            let x = tl.x0 + geometry.playhead;
            let stem = Rect::new(x - half(c.line_head_width), rect.y1, x + half(c.line_head_width), tl.y0 + c.line_base_y + half(c.line_track_height) + c.line_head_reach);
            out.b.rect(Key::of("knob-stem"), self.r(stem), &RectStyle::fill(faded(self.colour(c.shell_accent_tint), dim)));
        }
        button_face(&mut out.b, &self.kit(), Key::of("knob"), self.r(rect), c.line_knob_radius * self.s, Button::Primary, live);
        if self.look.focused == Some(Ctl::Timeline) || self.look.focused == Some(Ctl::Date) {
            chrome_controls::scene::ring(&mut out.b, &self.kit(), Key::of("knob"), self.r(rect), c.line_knob_radius * self.s, false);
        }
        if dim < 1.0 {
            let r = self.r(rect);
            out.b.rect(Key::of("knob-dim"), r, &RectStyle::fill(faded(self.colour(ColourRole::GlassChromeFlat), 1.0 - dim)).radius(c.line_knob_radius * self.s));
        }
        let ink = faded(self.ink(Ink::Tint), dim);
        let hour = timeline.position.floor() as i32;
        let font = |part: Part| if part == Part::Year { c.line_year_font } else { c.line_day_font };
        let space = self.shape("0 0", c.line_day_font, None).width - self.shape("00", c.line_day_font, None).width;
        let Some(slots) = widget_core::date::date_slots(hour, true, false, space, |part, text| self.shape(text, font(part), None).width) else { return };
        let r = self.r(rect);
        let gap = c.line_date_gap * self.s - space;
        let total = slots.width + gap;
        let sliding = geometry.knob == geometry.playhead && (timeline.playing || timeline.drawn != timeline.position);
        let centre = if sliding { r.centre().x } else { r.centre().x.round() };
        for placed in &slots.parts {
            let t = self.shape(&placed.text, font(placed.part), None);
            let (at, ink) = if placed.part == Part::Year { (placed.x + gap, faded(ink, c.line_year_opacity)) } else { (placed.x, ink) };
            let baseline = (mid(r.y0, r.y1) + half(t.ascent - t.descent)).round();
            let key = Key::of(("knob-date", placed.part as u8));
            let origin = Point::new(centre + (at - half(total)).round(), baseline);
            if sliding {
                out.b.sliding_text(key, origin, &t, ink);
            } else {
                out.b.text(key, origin, &t, ink);
            }
        }
        if let Some(hx) = self.look.line_hover.filter(|_| !self.look.scrubbing) {
            let tip_x = hx.clamp(geometry.left, geometry.right);
            let gx = ((tl.x0 + tip_x) * self.s).round() / self.s;
            let ghost = Rect::new(gx - half(c.line_ghost_width), tl.y0 + c.line_base_y - c.line_major_tick - c.line_tick_inset, gx + half(c.line_ghost_width), tl.y0 + c.line_base_y + c.line_major_tick);
            out.b.rect(Key::of("ghost"), self.r(ghost), &RectStyle::fill(faded(self.ink(Ink::Faint), dim)));
            let h = geometry.scale.hour(tip_x);
            let text = if timeline.gaps.iter().any(|&(a, z)| h > a && h < z) {
                crate::missing::RECORDING_GAP.to_owned()
            } else {
                widget_core::date::format_date_time(h.floor() as i32)
            };
            let shaped = self.shape(&text, c.line_tick_major_font, None);
            let w = shaped.width / self.s + c.line_tip_pad_x + c.line_tip_pad_x;
            let x0 = (tl.x0 + tip_x - half(w)).clamp(tl.x0, tl.x1 - w);
            let (before, after) = (rect.x0 - c.line_tip_gap - w, rect.x1 + c.line_tip_gap);
            let x0 = if x0 > before && x0 < after {
                let ahead = tl.x0 + tip_x >= mid(rect.x0, rect.x1);
                if (ahead && after + w <= tl.x1) || before < tl.x0 { after } else { before }
            } else {
                x0
            };
            let tip = Rect::new(x0, rect.y0, x0 + w, rect.y1);
            button_face(&mut out.b, &self.kit(), Key::of("tip"), self.r(tip), c.line_knob_radius * self.s, Button::Secondary, Live::default());
            let t = self.r(tip);
            let baseline = (mid(t.y0, t.y1) + half(shaped.ascent - shaped.descent)).round();
            out.b.text(Key::of("tip-text"), Point::new((t.x0 + c.line_tip_pad_x * self.s).round(), baseline), &shaped, self.ink(Ink::Text));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub left: f32,
    pub right: f32,
    pub playhead: f32,
    pub knob: f32,
    pub on: bool,
    pub scale: Scale,
}

impl Geometry {
    pub fn of(c: &ChromeStyle, tl: Rect, view: View, position: f64) -> Geometry {
        let w = tl.width();
        let (left, right) = (c.line_pad, (w - c.line_pad).max(c.line_pad));
        let scale = Scale { left, width: right - left, view };
        let playhead = scale.x(position);
        let on = playhead >= left - half(1.0) && playhead <= right + half(1.0);
        let reach = half(c.line_knob_width) + c.line_knob_inset;
        let knob = playhead.clamp(reach, (w - reach).max(reach));
        Geometry { left, right, playhead, knob, on, scale }
    }

    pub fn knob_rect(&self, c: &ChromeStyle, tl: Rect) -> Rect {
        let kx = tl.x0 + self.knob;
        Rect::new(kx - half(c.line_knob_width), tl.y0 + c.line_knob_top, kx + half(c.line_knob_width), tl.y0 + c.line_knob_top + c.line_knob_height)
    }

}
