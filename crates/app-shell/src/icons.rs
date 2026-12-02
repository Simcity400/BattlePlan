use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use widget_core::icons::{Part, grid, stroke_width};

pub use widget_core::icons::Icon;

pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let g = grid();
    let sx = rect.width() / g;
    let sy = rect.height() / g;
    let unit = sx.min(sy);
    let stroke = Stroke::new(stroke_width() * unit, color);
    let pt = |x: f32, y: f32| Pos2::new(rect.min.x + x * sx, rect.min.y + y * sy);
    for part in icon.parts() {
        match part {
            Part::Polyline(pts) => {
                if matches!(pts.as_slice(), [_, _, ..]) {
                    let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
                    painter.add(Shape::line(mapped, stroke));
                }
            }
            Part::Polygon(pts) => {
                if matches!(pts.as_slice(), [_, _, ..]) {
                    let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
                    painter.add(Shape::closed_line(mapped, stroke));
                }
            }
            Part::Circle { cx, cy, r } => {
                painter.circle_stroke(pt(*cx, *cy), *r * unit, stroke);
            }
            Part::Dot { cx, cy, r } => {
                painter.circle_filled(pt(*cx, *cy), *r * unit, color);
            }
            Part::Rect { x, y, w, h, rx } => {
                let box_ = Rect::from_min_max(pt(*x, *y), pt(*x + *w, *y + *h));
                let radius = CornerRadius::same((*rx * unit).round().clamp(0.0, f32::from(u8::MAX)) as u8);
                painter.rect_stroke(box_, radius, stroke, StrokeKind::Middle);
            }
            Part::FilledRect { x, y, w, h, rx } => {
                let box_ = Rect::from_min_max(pt(*x, *y), pt(*x + *w, *y + *h));
                let radius = CornerRadius::same((*rx * unit).round().clamp(0.0, f32::from(u8::MAX)) as u8);
                painter.rect_filled(box_, radius, color);
            }
            Part::Arc { cx, cy, r, start_deg, end_deg } => {
                let c = pt(*cx, *cy);
                let rad = *r * unit;
                let a0 = start_deg.to_radians();
                let a1 = end_deg.to_radians();
                let steps = scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome.icon_arc_steps_count as usize;
                let pts: Vec<Pos2> = (0..=steps)
                    .map(|step| {
                        let t = step as f32 / steps as f32;
                        let a = a0 + (a1 - a0) * t;
                        Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
                    })
                    .collect();
                painter.add(Shape::line(pts, stroke));
            }
            Part::FilledPoly(pts) => {
                if matches!(pts.as_slice(), [_, _, _, ..]) {
                    let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
                    painter.add(Shape::convex_polygon(mapped, color, Stroke::NONE));
                }
            }
        }
    }
}

pub fn draw(ui: &mut Ui, size: f32, icon: Icon, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), rect, icon, color);
    response
}

pub fn button(ui: &mut Ui, kit: &crate::components::Kit, icon: Icon, size: f32, glyph: f32, name: &str, enabled: bool) -> Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    let fill = if !enabled {
        Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_hover_band)
    } else {
        Color32::TRANSPARENT
    };
    let radius = kit.radius(c.chip_radius);
    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let ink = if !enabled {
        kit.faded(c.quiet_ink, c.disabled_opacity)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_ink)
    } else {
        kit.ink(c.quiet_ink)
    };
    let box_ = Rect::from_center_size(rect.center(), Vec2::splat(glyph));
    paint(painter, box_, icon, ink);
    response.on_hover_text(name)
}

#[cfg(test)]
mod tests {
    use super::{Icon, draw, paint};

    #[test]
    fn every_shared_icon_paints_shapes_into_egui_from_widget_cores_art() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for &icon in Icon::ALL {
                draw(ui, 16.0, icon, egui::Color32::WHITE);
            }
            let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(20.0, 20.0));
            paint(ui.painter(), rect, Icon::Settings, egui::Color32::LIGHT_GRAY);
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty(), "every shared icon produces egui paint shapes");
    }
}
