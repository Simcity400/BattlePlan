use egui::{Rect, Stroke, StrokeKind, Ui, Vec2};
use scene_marks::{Key, RectStyle, SceneBuilder};
use scene_style::{ChromeStyle, ColourRole, Tokens, TypeRole};

use crate::metrics::{self, Density};
use crate::scene::{Live, Paint};
use crate::text::{colour, radius, rich_text};

pub const ARROWS: [&str; 4] = ["↑", "↓", "←", "→"];

pub fn font(c: &ChromeStyle, density: Density, part: &str) -> TypeRole {
    let caps = metrics::keycap(c, density);
    if ARROWS.contains(&part) { caps.arrow_font } else { caps.font }
}

pub fn ink(c: &ChromeStyle, matched: bool) -> ColourRole {
    if matched { ColourRole::AccentInk } else { c.overlay_ink }
}

pub fn face(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: scene_marks::Rect, lit: bool) {
    let c = p.c;
    let corner = p.tokens.radius.get(scene_style::RadiusRole::Mark);
    let line = c.control_stroke * p.scale;
    let fill = if lit { c.button_hover_band } else { c.button_band };
    b.rect(key, rect, &RectStyle::fill(p.ink(fill)).radius(corner).stroke(line, p.ink(c.control_line)));
    let lip = scene_marks::Rect::new(rect.x0 + corner.min(rect.width() / 2.0), rect.y1 - line - line, rect.x1 - corner.min(rect.width() / 2.0), rect.y1 - line);
    b.rect(key.child("lip"), lip, &RectStyle::fill(p.ink(c.control_line)));
}

pub fn group(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: scene_marks::Rect, live: Live) {
    let corner = p.tokens.radius.get(p.c.chip_radius);
    if live.ring {
        crate::scene::ring(b, p, key, rect, corner, false);
    }
}

pub fn field(b: &mut SceneBuilder, p: &Paint<'_>, key: Key, rect: scene_marks::Rect, refused: bool) {
    let c = p.c;
    let (width, line) = if refused { (c.focus_stroke, c.negative_ink) } else { (c.focus_stroke, c.focus_line) };
    b.rect(key, rect, &RectStyle::fill(p.ink(c.button_band)).radius(p.tokens.radius.get(c.chip_radius)).stroke(width * p.scale, p.ink(line)));
}

fn galley(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, density: Density, part: &str, matched: bool) -> std::sync::Arc<egui::Galley> {
    let text = rich_text(tokens, part, font(c, density, part), colour(tokens, ink(c, matched)));
    egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button)
}

pub fn width(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, density: Density, parts: &[String]) -> f32 {
    let caps = metrics::keycap(c, density);
    let faces: f32 = parts.iter().map(|part| (galley(ui, c, tokens, density, part, false).size().x + caps.pad_x + caps.pad_x).max(caps.min_width)).sum();
    faces + caps.gap * parts.len().saturating_sub(1) as f32
}

pub fn paint(ui: &Ui, c: &ChromeStyle, tokens: &Tokens, density: Density, right: f32, centre_y: f32, parts: &[String]) -> Rect {
    let caps = metrics::keycap(c, density);
    let corner = radius(tokens, scene_style::RadiusRole::Mark);
    let painter = ui.painter();
    let mut x = right - width(ui, c, tokens, density, parts);
    let left = x;
    for part in parts {
        let text = galley(ui, c, tokens, density, part, false);
        let size = Vec2::new((text.size().x + caps.pad_x + caps.pad_x).max(caps.min_width), caps.height);
        let rect = Rect::from_min_size(egui::pos2(x, centre_y - caps.height / 2.0), size);
        painter.rect_filled(rect, corner, colour(tokens, c.button_band));
        painter.rect_stroke(rect, corner, Stroke::new(c.control_stroke, colour(tokens, c.control_line)), StrokeKind::Inside);
        let lip = Rect::from_min_max(egui::pos2(rect.left() + f32::from(corner.sw), rect.bottom() - c.control_stroke * 2.0), egui::pos2(rect.right() - f32::from(corner.se), rect.bottom() - c.control_stroke));
        painter.rect_filled(lip, 0.0, colour(tokens, c.control_line));
        painter.galley(rect.center() - text.size() / 2.0, text, colour(tokens, c.overlay_ink));
        x = rect.right() + caps.gap;
    }
    Rect::from_min_max(egui::pos2(left, centre_y - caps.height / 2.0), egui::pos2(right, centre_y + caps.height / 2.0))
}

pub fn spoken(chords: &[String]) -> String {
    chords.join(" or ")
}
