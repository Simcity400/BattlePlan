use egui::{Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, TextureId, Ui, Vec2};
use scene_style::{ChromeStyle, FrameStyle, MissingStyle, StrokeRole, Tokens};

pub use widget_core::flag::NOT_RECORDED;

use crate::text::colour;

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub tokens: &'a Tokens,
    pub chrome: &'a ChromeStyle,
    pub frame: &'a FrameStyle,
    pub missing: &'a MissingStyle,
}

fn egui_colour(c: scene_marks::Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), c.a())
}

fn corner(radius: f32) -> CornerRadius {
    CornerRadius::same(radius.round().clamp(0.0, f32::from(u8::MAX)) as u8)
}

pub fn flag(ui: &mut Ui, look: &Look<'_>, size: Vec2, texture: Option<TextureId>, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let radius = corner(widget_core::flag::radius(look.chrome));
    match texture {
        Some(texture) => {
            let painter = ui.painter();
            painter.image(texture, rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            painter.rect_stroke(rect, radius, Stroke::new(look.tokens.stroke.get(StrokeRole::Hairline), colour(look.tokens, look.frame.art_edge)), StrokeKind::Inside);
            if name.is_empty() { response } else { response.on_hover_text(name) }
        }
        None => {
            not_recorded(ui, look, rect);
            response.on_hover_text(if name.is_empty() { NOT_RECORDED.to_owned() } else { format!("{name} · {NOT_RECORDED}") })
        }
    }
}

pub fn not_recorded(ui: &Ui, look: &Look<'_>, rect: Rect) {
    let shown = widget_core::flag::placeholder(look.tokens, look.frame, look.missing, scene_marks::Rect::new(rect.min.x, rect.min.y, rect.max.x, rect.max.y));
    let hatch = shown.hatch;
    let radius = corner(hatch.radius);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, radius, egui_colour(hatch.ground));
    let line = Stroke::new(hatch.width, egui_colour(hatch.line));
    let pitch = hatch.pitch.max(1.0);
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        painter.line_segment([egui::pos2(x, rect.bottom()), egui::pos2(x + rect.height(), rect.top())], line);
        x += pitch;
    }
    painter.rect_stroke(rect, radius, Stroke::new(shown.edge_width, egui_colour(shown.edge)), StrokeKind::Inside);
}
