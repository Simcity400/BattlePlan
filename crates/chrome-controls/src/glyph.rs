use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use widget_core::icons::{Part, grid, stroke_width};

pub use widget_core::icons::Icon;

pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let g = grid();
    let sx = rect.width() / g;
    let sy = rect.height() / g;
    let unit = sx.min(sy);
    let stroke = Stroke::new(stroke_width() * unit, color);
    let pt = |x: f32, y: f32| Pos2::new(rect.min.x + x * sx, rect.min.y + y * sy);
    let corner = |rx: f32| CornerRadius::same((rx * unit).round().clamp(0.0, f32::from(u8::MAX)) as u8);
    for part in icon.parts() {
        match part {
            Part::Polyline(pts) => {
                if matches!(pts.as_slice(), [_, _, ..]) {
                    painter.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
                }
            }
            Part::Polygon(pts) => {
                if matches!(pts.as_slice(), [_, _, ..]) {
                    painter.add(Shape::closed_line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
                }
            }
            Part::Circle { cx, cy, r } => {
                painter.circle_stroke(pt(*cx, *cy), *r * unit, stroke);
            }
            Part::Dot { cx, cy, r } => {
                painter.circle_filled(pt(*cx, *cy), *r * unit, color);
            }
            Part::Rect { x, y, w, h, rx } => {
                painter.rect_stroke(Rect::from_min_max(pt(*x, *y), pt(*x + *w, *y + *h)), corner(*rx), stroke, StrokeKind::Middle);
            }
            Part::FilledRect { x, y, w, h, rx } => {
                painter.rect_filled(Rect::from_min_max(pt(*x, *y), pt(*x + *w, *y + *h)), corner(*rx), color);
            }
            Part::Arc { cx, cy, r, start_deg, end_deg } => {
                let centre = pt(*cx, *cy);
                let reach = *r * unit;
                let (from, to) = (start_deg.to_radians(), end_deg.to_radians());
                let steps = scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.icon_arc_steps_count as usize;
                let pts = (0..=steps).map(|step| {
                    let turn = from + (to - from) * step as f32 / steps as f32;
                    Pos2::new(centre.x + reach * turn.cos(), centre.y + reach * turn.sin())
                });
                painter.add(Shape::line(pts.collect(), stroke));
            }
            Part::FilledPoly(pts) => {
                if matches!(pts.as_slice(), [_, _, _, ..]) {
                    painter.add(Shape::convex_polygon(pts.iter().map(|&(x, y)| pt(x, y)).collect(), color, Stroke::NONE));
                }
            }
        }
    }
}
