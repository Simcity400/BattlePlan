use scene_marks::{ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, Shadow};
use scene_style::ChromeStyle;
use widget_core::Ctx;

pub use app_base::chrome_host::Use;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub cuts: Vec<Use>,
    pub opacity: f32,
    pub hover: Option<(Use, String)>,
}

impl Overlay {
    pub fn is_empty(&self) -> bool {
        (self.cuts.is_empty() || self.opacity <= 0.0) && self.hover.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub rect: Rect,
    pub radius: f32,
}

pub fn cut(shown: Use, c: &ChromeStyle) -> Cut {
    let pad = c.spotlight_pad;
    let r = shown.rect;
    Cut { rect: Rect::new(r.min.x - pad, r.min.y - pad, r.max.x + pad, r.max.y + pad), radius: (shown.radius + pad).clamp(c.spotlight_radius_min, c.spotlight_radius_max) }
}

pub use app_base::usage::merged;

pub fn dimmed(screen: Rect, holes: &[Rect]) -> Vec<Rect> {
    let mut ys: Vec<f32> = vec![screen.y0, screen.y1];
    for hole in holes {
        ys.extend([hole.y0.clamp(screen.y0, screen.y1), hole.y1.clamp(screen.y0, screen.y1)]);
    }
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut out: Vec<Rect> = Vec::new();
    for (&top, &bottom) in ys.iter().zip(ys.iter().skip(1)) {
        if bottom <= top {
            continue;
        }
        let mut spans: Vec<(f32, f32)> = holes.iter().filter(|hole| hole.y0 < bottom && hole.y1 > top).map(|hole| (hole.x0.max(screen.x0), hole.x1.min(screen.x1))).filter(|(a, b)| b > a).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = screen.x0;
        let mut add = |from: f32, to: f32| {
            if to <= from {
                return;
            }
            match out.iter_mut().rev().take_while(|held| held.y1 >= top).find(|held| held.y1 == top && held.x0 == from && held.x1 == to) {
                Some(held) => held.y1 = bottom,
                None => out.push(Rect::new(from, top, to, bottom)),
            }
        };
        for (from, to) in spans {
            if from > x {
                add(x, from);
            }
            x = x.max(to);
        }
        add(x, screen.x1);
    }
    out
}

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(f32::from(color.a()) / f32::from(u8::MAX) * opacity)
}

fn mixed(a: Color, b: Color, share: f32) -> Color {
    let mix = |x: u8, y: u8| (f32::from(x) * share + f32::from(y) * (1.0 - share)).round() as u8;
    Color::rgba(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), u8::MAX)
}

pub struct Paint<'a> {
    pub cx: &'a Ctx<'a>,
    pub c: &'a ChromeStyle,
    pub s: f32,
    pub screen: Rect,
}

impl Paint<'_> {
    fn px(&self, cut: Cut) -> Cut {
        let s = self.s;
        Cut { rect: Rect::new(cut.rect.x0 * s, cut.rect.y0 * s, cut.rect.x1 * s, cut.rect.y1 * s), radius: cut.radius * s }
    }

    pub fn draw(&self, b: &mut SceneBuilder, overlay: &Overlay) {
        if !overlay.cuts.is_empty() && overlay.opacity > 0.0 {
            self.spotlight(b, overlay);
        }
        if let Some((shown, label)) = &overlay.hover {
            self.hover(b, *shown, label);
        }
    }

    fn spotlight(&self, b: &mut SceneBuilder, overlay: &Overlay) {
        let c = self.c;
        let opacity = overlay.opacity;
        let cuts: Vec<Cut> = overlay.cuts.iter().map(|shown| self.px(cut(*shown, c))).collect();
        let dim = faded(faded(self.cx.ink(c.spotlight_dim_band), c.spotlight_dim_opacity), opacity);
        let holes: Vec<Rect> = cuts.iter().map(|cut| cut.rect).collect();
        for (n, rect) in dimmed(self.screen, &holes).into_iter().enumerate() {
            b.rect(Key::of(("spotlight dim", n)), rect, &RectStyle::fill(dim));
        }
        use std::f32::consts::{FRAC_PI_2 as quarter, PI};
        for (n, cut) in cuts.iter().enumerate() {
            let (r, x0, y0, x1, y1) = (cut.radius.min(crate::frame::half(cut.rect.width())).min(crate::frame::half(cut.rect.height())), cut.rect.x0, cut.rect.y0, cut.rect.x1, cut.rect.y1);
            let corners = [((x0, y0), (x0 + r, y0 + r), PI), ((x1 - r, y0), (x1 - r, y0 + r), PI + quarter), ((x1 - r, y1 - r), (x1 - r, y1 - r), 0.0), ((x0, y1 - r), (x0 + r, y1 - r), quarter)];
            for (k, ((sx, sy), (cx, cy), start)) in corners.into_iter().enumerate() {
                let square = Rect::new(sx, sy, sx + r, sy + r);
                if r <= 0.0 || holes.iter().enumerate().any(|(other, hole)| other != n && hole.x0 <= square.x0 && hole.y0 <= square.y0 && hole.x1 >= square.x1 && hole.y1 >= square.y1) {
                    continue;
                }
                let clip = b.clip(square);
                b.set_clip(clip);
                b.sector(Key::of(("spotlight corner", n, k)), Point::new(cx, cy), (r, r * std::f32::consts::SQRT_2 + self.s), (start, start + quarter), 0.0, dim);
                b.set_clip(ClipId::WIDGET);
            }
        }
        let focus = self.cx.ink(c.spotlight_glow_tint);
        let white = self.cx.ink(c.spotlight_white_tint);
        let glow = faded(mixed(focus, white, c.spotlight_glow_mix_ratio), c.spotlight_glow_opacity * opacity);
        let fill = faded(focus, c.spotlight_glow_fill_opacity * c.spotlight_glow_opacity * opacity);
        for (n, cut) in cuts.iter().enumerate() {
            b.shadow(Key::of(("spotlight glow blur", n)), cut.rect, cut.radius, &Shadow { dx: 0.0, dy: 0.0, blur: c.spotlight_glow_blur * self.s, spread: 0.0, color: glow });
            b.rect(Key::of(("spotlight glow", n)), cut.rect, &RectStyle::fill(fill).radius(cut.radius).stroke(c.spotlight_glow_stroke * self.s, glow));
        }
    }

    fn hover(&self, b: &mut SceneBuilder, shown: Use, label: &str) {
        let c = self.c;
        let s = self.s;
        let cut = self.px(cut(shown, c));
        let focus = self.cx.ink(c.spotlight_glow_tint);
        let white = self.cx.ink(c.spotlight_white_tint);
        let ring = c.inspect_ring_stroke * s;
        b.shadow(Key::of("inspect glow"), cut.rect, cut.radius, &Shadow { dx: 0.0, dy: 0.0, blur: c.inspect_glow_blur * s, spread: 0.0, color: faded(focus, c.inspect_glow_opacity) });
        let outer = Rect::new(cut.rect.x0 - ring, cut.rect.y0 - ring, cut.rect.x1 + ring, cut.rect.y1 + ring);
        b.rect(Key::of("inspect ring"), outer, &RectStyle::fill(Color::TRANSPARENT).radius(cut.radius + ring).stroke(ring, faded(focus, c.inspect_ring_opacity)));
        b.rect(Key::of("inspect box"), cut.rect, &RectStyle::fill(faded(focus, c.inspect_fill_opacity)).radius(cut.radius).stroke(c.inspect_stroke * s, mixed(focus, white, c.inspect_mix_ratio)));
        let style = self.cx.ty(scene_style::TypeRole::Label);
        let (pad_x, pad_y) = (c.text_tooltip_pad_x * s, c.text_tooltip_compact_pad_y * s);
        let shaped = self.cx.text.shape(label, &style, Some((self.screen.width() - pad_x - pad_x).max(0.0)));
        let (width, height) = (shaped.width + pad_x + pad_x, style.line_height + pad_y + pad_y);
        let gap = c.inspect_label_gap * s;
        let below = cut.rect.y0 < c.inspect_flip_below * s;
        let top = if below { cut.rect.y1 + gap } else { cut.rect.y0 - gap - height };
        let left = cut.rect.x0.min(self.screen.x1 - width).max(self.screen.x0);
        let top = top.min(self.screen.y1 - height).max(self.screen.y0);
        let chip = Rect::from_size(left, top, width, height);
        let paint = chrome_controls::scene::Paint { c, tokens: self.cx.tokens, scale: s, opacity: 1.0 };
        chrome_controls::scene::floating_surface(b, &paint, Key::of("inspect chip"), chip, scene_style::FloatingSurface::Hover, self.cx.radius(c.tooltip_radius), Some(c.tooltip_elevation));
        let baseline = f32::midpoint(chip.y0, chip.y1) + f32::midpoint(shaped.ascent - shaped.descent, 0.0);
        b.text(Key::of("inspect label"), Point::new((chip.x0 + pad_x).round(), baseline.round()), &shaped, self.cx.ink(c.overlay_ink));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> ChromeStyle {
        let scale = scene_style::Scale::new(1.0).expect("a unit scale");
        scene_style::FamilyStyles::at(scale).chrome
    }

    fn shown(x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> Use {
        Use { rect: egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1)), radius }
    }

    #[test]
    fn a_cut_out_pads_its_mark_and_clamps_the_corner_but_never_the_screen_edge() {
        let c = style();
        assert_eq!((c.spotlight_pad, c.spotlight_radius_min, c.spotlight_radius_max), (5.0, 7.0, 18.0));
        assert_eq!(cut(shown(10.0, 20.0, 50.0, 40.0, 0.0), &c), Cut { rect: Rect::new(5.0, 15.0, 55.0, 45.0), radius: 7.0 }, "a square mark still gets the least radius");
        assert_eq!(cut(shown(10.0, 20.0, 50.0, 40.0, 6.0), &c).radius, 11.0, "the mark's radius plus the pad");
        assert_eq!(cut(shown(10.0, 20.0, 50.0, 40.0, 40.0), &c).radius, 18.0, "a round mark stops at the largest radius");
        assert_eq!(cut(shown(-30.0, -8.0, 20.0, 12.0, 4.0), &c).rect, Rect::new(-35.0, -13.0, 25.0, 17.0), "a mark running off screen keeps its true bounds");
    }

    #[test]
    fn marks_with_the_same_rounded_rect_merge_into_one_use() {
        let uses = merged([shown(10.0, 10.0, 40.0, 20.0, 2.0), shown(10.2, 9.8, 40.1, 20.0, 4.0), shown(10.0, 30.0, 40.0, 40.0, 2.0)]);
        assert_eq!(uses.len(), 2);
    }

    #[test]
    fn the_dimmer_covers_the_screen_except_each_hole() {
        let screen = Rect::new(0.0, 0.0, 100.0, 100.0);
        let holes = [Rect::new(10.0, 10.0, 30.0, 30.0), Rect::new(50.0, 20.0, 70.0, 60.0), Rect::new(-20.0, 80.0, 20.0, 120.0)];
        let dim = dimmed(screen, &holes);
        let area: f32 = dim.iter().map(|rect| rect.width() * rect.height()).sum();
        let holes_inside = 20.0 * 20.0 + 20.0 * 40.0 + 20.0 * 20.0;
        assert!((area - (100.0 * 100.0 - holes_inside)).abs() < 0.01, "{area}");
        for (i, a) in dim.iter().enumerate() {
            assert!(holes.iter().all(|hole| a.x1 <= hole.x0 || a.x0 >= hole.x1 || a.y1 <= hole.y0 || a.y0 >= hole.y1), "{a:?} covers a hole");
            assert!(dim[i + 1..].iter().all(|b| a.x1 <= b.x0 || a.x0 >= b.x1 || a.y1 <= b.y0 || a.y0 >= b.y1), "{a:?} overlaps another strip");
        }
    }
}
