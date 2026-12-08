use std::f32::consts::TAU;
use std::hash::Hash;

use scene_marks::{Area, AreaPaint, Color, Key, Point, Rect, RectStyle, SceneBuilder};

use crate::out::Out;

pub use widget_data::icons::*;

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, icon: Icon, color: Color) {
    draw_marks(&mut out.b, key, rect, icon, color);
}

pub fn draw_marks(marks: &mut SceneBuilder, key: Key, rect: Rect, icon: Icon, color: Color) {
    let g = grid();
    let sx = rect.width() / g;
    let sy = rect.height() / g;
    let unit = sx.min(sy);
    let sw = stroke_width() * unit;
    let hw = f32::midpoint(sw, 0.0);
    let pt = |x: f32, y: f32| Point::new(rect.x0 + x * sx, rect.y0 + y * sy);
    for (pi, part) in icon.parts().iter().enumerate() {
        let pk = key.child(pi);
        match part {
            Part::Polyline(pts) => {
                for (si, pair) in pts.windows(1 + 1).enumerate() {
                    let (a, b) = (pt(pair[0].0, pair[0].1), pt(pair[1].0, pair[1].1));
                    marks.line(pk.child(si), (a, b), sw, color);
                }
            }
            Part::Polygon(pts) => {
                if let Some(&first) = pts.first() {
                    for (si, pair) in pts.windows(1 + 1).enumerate() {
                        let (a, b) = (pt(pair[0].0, pair[0].1), pt(pair[1].0, pair[1].1));
                        marks.line(pk.child(si), (a, b), sw, color);
                    }
                    if let Some(&last) = pts.last()
                        && pts.len() > 1
                    {
                        marks.line(pk.child(pts.len()), (pt(last.0, last.1), pt(first.0, first.1)), sw, color);
                    }
                }
            }
            Part::Circle { cx, cy, r } => {
                let rad = *r * unit;
                marks.sector(pk, pt(*cx, *cy), ((rad - hw).max(0.0), rad + hw), (0.0, TAU), 0.0, color);
            }
            Part::Dot { cx, cy, r } => {
                let rad = *r * unit;
                let c = pt(*cx, *cy);
                let box_ = Rect::new(c.x - rad, c.y - rad, c.x + rad, c.y + rad);
                marks.rect(pk, box_, &RectStyle::fill(color).radius(rad));
            }
            Part::Rect { x, y, w, h, rx } => {
                let box_ = Rect::new(rect.x0 + *x * sx - hw, rect.y0 + *y * sy - hw, rect.x0 + (*x + *w) * sx + hw, rect.y0 + (*y + *h) * sy + hw);
                let rad = (*rx * unit + hw).min(f32::midpoint(box_.width().min(box_.height()), 0.0));
                marks.rect(pk, box_, &RectStyle::fill(Color::TRANSPARENT).radius(rad).stroke(sw, color));
            }
            Part::FilledRect { x, y, w, h, rx } => {
                let box_ = Rect::new(rect.x0 + *x * sx, rect.y0 + *y * sy, rect.x0 + (*x + *w) * sx, rect.y0 + (*y + *h) * sy);
                marks.rect(pk, box_, &RectStyle::fill(color).radius(*rx * unit));
            }
            Part::Arc { cx, cy, r, start_deg, end_deg } => {
                let rad = *r * unit;
                let c = pt(*cx, *cy);
                let a0 = start_deg.to_radians();
                let a1 = end_deg.to_radians();
                marks.sector(pk, c, ((rad - hw).max(0.0), rad + hw), (a0, a1), 0.0, color);
                let p0 = Point::new(c.x + rad * a0.cos(), c.y + rad * a0.sin());
                let p1 = Point::new(c.x + rad * a1.cos(), c.y + rad * a1.sin());
                marks.line(pk.child("a"), (p0, p0), sw, color);
                marks.line(pk.child("b"), (p1, p1), sw, color);
            }
            Part::FilledPoly(pts) => {
                let mapped: Vec<Point> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
                if let (Some(&p0), Some(&p1), Some(&p2)) = (mapped.first(), mapped.get(1), mapped.get(1 + 1)) {
                    let mid = f32::midpoint(p0.y, p2.y);
                    marks.area(pk.child("t"), Area { x0: p0.x, x1: p1.x, top0: p0.y, top1: p1.y, bottom: mid }, &AreaPaint::Solid(color));
                    marks.area(pk.child("b"), Area { x0: p2.x, x1: p1.x, top0: p2.y, top1: p1.y, bottom: mid }, &AreaPaint::Solid(color));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Icon, draw, grid, stroke_width};
    use scene_marks::{Color, Fades, Key, Rect, Scene};
    use crate::out::Out;

    #[test]
    fn every_icon_parses_with_valid_geometry_and_draws_marks() {
        assert!((grid() - 24.0).abs() < 1e-4);
        assert!((stroke_width() - 1.75).abs() < 1e-4);
        for &icon in Icon::ALL {
            assert_eq!(Icon::from_name(icon.name()), Some(icon), "round-trip {}", icon.name());
            assert_eq!(Icon::from_handle(&icon.art().handle), Some(icon), "handle round-trip {}", icon.name());
            assert!(!icon.parts().is_empty(), "{} has no icon geometry", icon.name());
            let mut out: Out<()> = Out::new();
            draw(&mut out, Key::of(icon.name()), Rect::from_size(0.0, 0.0, 16.0, 16.0), icon, Color::hex(0xffffff));
            let (build, _) = out.finish();
            let mut scene = Scene::new();
            scene.reconcile(build, Fades::NONE);
            assert!(!scene.draw_list().is_empty(), "{} drew no marks", icon.name());
            assert!(scene.faults().is_empty(), "{} produced scene faults: {}", icon.name(), scene.faults());
        }
    }
}
