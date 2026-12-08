use egui::{Rect, Stroke, Ui, Vec2};
use scene_style::{ChromeStyle, ColourRole, FrameStyle, Tokens};

use crate::glyph::{self, Icon};
use crate::text::colour;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Check,
    Checking,
    Available,
    Downloading(u8),
    Ready,
}

impl Glyph {
    pub fn icon(self) -> Icon {
        match self {
            Glyph::Check | Glyph::Checking => Icon::RefreshCw,
            Glyph::Available | Glyph::Downloading(_) => Icon::Download,
            Glyph::Ready => Icon::Refresh,
        }
    }
}

fn arc(ui: &Ui, c: &ChromeStyle, rect: Rect, start: f32, sweep: f32, ink: egui::Color32) {
    let stroke = c.bar_ring_stroke;
    let r = (rect.width().min(rect.height()) * 0.5 - stroke).max(0.0);
    let steps = (c.icon_arc_steps_count.max(2) as f32 * (sweep / std::f32::consts::TAU).abs().max(0.25)).ceil() as usize;
    let points: Vec<egui::Pos2> = (0..=steps).map(|step| start + sweep * step as f32 / steps as f32).map(|a| rect.center() + Vec2::new(a.cos(), a.sin()) * r).collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(stroke, ink)));
}

pub fn marks(ui: &Ui, c: &ChromeStyle, frame: &FrameStyle, tokens: &Tokens, rect: Rect, glyph: Glyph, failed: bool, reduced: bool) {
    let top = -std::f32::consts::FRAC_PI_2;
    let flag = colour(tokens, if failed { c.warning_mark } else { c.primary_band });
    match glyph {
        Glyph::Checking => {
            let period = (frame.spinner_turn_ms as f32 / 1000.0).max(f32::EPSILON);
            let turn = if reduced { 0.0 } else { (ui.input(|input| input.time) as f32 / period).fract() * std::f32::consts::TAU };
            arc(ui, c, rect, top + turn, std::f32::consts::FRAC_PI_2, colour(tokens, c.shell_accent_tint));
            if !reduced {
                ui.ctx().request_repaint();
            }
        }
        Glyph::Downloading(percent) => {
            arc(ui, c, rect, top, std::f32::consts::TAU, colour(tokens, c.shell_track));
            arc(ui, c, rect, top, std::f32::consts::TAU * f32::from(percent.min(100)) / 100.0, colour(tokens, c.shell_accent_tint));
        }
        Glyph::Available => {
            let at = egui::pos2(rect.right() - rect.width() * 0.28, rect.top() + rect.height() * 0.28);
            ui.painter().circle_filled(at, c.aircraft_status_dot_radius, flag);
        }
        Glyph::Ready => {
            let reach = c.aircraft_status_dot_radius * 2.0;
            let at = egui::pos2(rect.right() - rect.width() * 0.28, rect.bottom() - rect.height() * 0.28);
            ui.painter().circle_filled(at, reach, flag);
            glyph::paint(ui.painter(), Rect::from_center_size(at, Vec2::splat(reach * 1.6)), if failed { Icon::Alert } else { Icon::Check }, colour(tokens, ColourRole::TextOnAccent));
        }
        Glyph::Check => {}
    }
}
