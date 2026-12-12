use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2};
use scene_style::{ChromeStyle, ColourRole, FrameStyle, Tokens};

use crate::glyph::{self, Icon};
use crate::text::colour;
use crate::{Availability, access, focus, metrics};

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

pub fn sidebar_button(ui: &mut egui::Ui, c: &ChromeStyle, tokens: &Tokens, glyph: Glyph, name: &str, availability: Availability<'_>) -> egui::Response {
    let size = metrics::shell_icon_button(c);
    let open = availability.open();
    let sense = if open { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size.hit), sense);
    let focused = focus::ring(&response);
    let active = open && (response.hovered() || focused);
    let fill = if open && response.is_pointer_button_down_on() {
        colour(tokens, c.button_press_band)
    } else if active {
        colour(tokens, c.row_hover_band)
    } else if matches!(glyph, Glyph::Check | Glyph::Checking) {
        Color32::TRANSPARENT
    } else {
        colour(tokens, c.button_band)
    };
    let outline = Stroke::new(c.control_stroke, colour(tokens, c.control_line));
    let radius = size.hit * 0.5;
    ui.painter().circle(rect.center(), radius - outline.width * 0.5, fill, outline);
    let ink = if glyph == Glyph::Check && !active { c.overlay_quiet_ink } else { c.overlay_ink };
    let ink = colour(tokens, ink);
    let ink = if !open && glyph == Glyph::Check { ink.gamma_multiply(c.disabled_opacity) } else { ink };
    glyph::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(size.glyph)), glyph.icon(), ink);
    if focused {
        focus::paint_ring(ui, tokens, rect, radius.into(), false);
    }
    access::button(&response, name, availability);
    response
}

pub struct Marks {
    pub shapes: Vec<Shape>,
    pub badge: Option<(Rect, Icon, Color32)>,
    pub turning: bool,
}

fn arc(c: &ChromeStyle, rect: Rect, start: f32, sweep: f32, ink: Color32) -> Shape {
    let stroke = c.bar_ring_stroke;
    let r = (rect.width().min(rect.height()) / 2.0 - stroke).max(0.0);
    let steps = c.icon_arc_steps_count.max(2) as usize;
    let points: Vec<Pos2> = (0..=steps).map(|step| start + sweep * step as f32 / steps as f32).map(|a| rect.center() + Vec2::new(a.cos(), a.sin()) * r).collect();
    Shape::line(points, Stroke::new(stroke, ink))
}

pub fn marks(c: &ChromeStyle, frame: &FrameStyle, tokens: &Tokens, rect: Rect, glyph: Glyph, failed: bool, seconds: f64, reduced: bool) -> Marks {
    let top = -std::f32::consts::FRAC_PI_2;
    let flag = colour(tokens, if failed { c.warning_mark } else { c.primary_band });
    let corner = Vec2::splat(c.notice_gap);
    let mut marks = Marks { shapes: Vec::new(), badge: None, turning: false };
    match glyph {
        Glyph::Checking => {
            let period = std::time::Duration::from_millis(u64::from(frame.spinner_turn_ms)).as_secs_f32().max(f32::EPSILON);
            let turn = if reduced { 0.0 } else { (seconds as f32 / period).fract() * std::f32::consts::TAU };
            marks.shapes.push(arc(c, rect, top + turn, std::f32::consts::FRAC_PI_2, colour(tokens, c.shell_accent_tint)));
            marks.turning = !reduced;
        }
        Glyph::Downloading(percent) => {
            marks.shapes.push(arc(c, rect, top, std::f32::consts::TAU, colour(tokens, c.shell_track)));
            marks.shapes.push(arc(c, rect, top, std::f32::consts::TAU * f32::from(percent.min(100)) / 100.0, colour(tokens, c.shell_accent_tint)));
        }
        Glyph::Available => {
            let at = Pos2::new(rect.right() - corner.x, rect.top() + corner.y);
            marks.shapes.push(Shape::circle_filled(at, c.aircraft_status_dot_radius, flag));
        }
        Glyph::Ready => {
            let reach = c.aircraft_status_dot_radius * 2.0;
            let at = Pos2::new(rect.right() - corner.x, rect.bottom() - corner.y);
            marks.shapes.push(Shape::circle_filled(at, reach, flag));
            marks.badge = Some((Rect::from_center_size(at, Vec2::splat(reach * 1.6)), if failed { Icon::Alert } else { Icon::Check }, colour(tokens, ColourRole::TextOnAccent)));
        }
        Glyph::Check => {}
    }
    marks
}
