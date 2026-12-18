use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, Vec2};
use scene_style::{ChromeStyle, Tokens};

use crate::metrics::{self, Density};
use crate::state::Availability;
use crate::text::{colour, radius, rich_text};
use crate::{access, focus, scene};

pub fn roving(ctx: &egui::Context, ids: &[Id], selected: Option<usize>) -> Option<usize> {
    let focused = ctx.memory(|memory| memory.focused())?;
    let at = ids.iter().position(|id| *id == focused)?;
    let (back, forward) = ctx.input(|input| (input.key_pressed(egui::Key::ArrowLeft) || input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::ArrowRight) || input.key_pressed(egui::Key::ArrowDown)));
    let count = ids.len();
    let next = match (back, forward) {
        (true, false) => (at + count - 1) % count,
        (false, true) => (at + 1) % count,
        _ => return None,
    };
    ctx.memory_mut(|memory| memory.request_focus(ids[next]));
    (selected != Some(next)).then_some(next)
}

#[derive(Clone, Copy, Debug)]
pub struct Choices<'a, T> {
    pub name: &'a str,
    pub current: T,
    pub options: &'a [(T, &'a str)],
    pub availability: Availability<'a>,
}

pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, density: Density, choices: &Choices<'_, T>) -> Option<T> {
    ui.scope_builder(egui::UiBuilder::new().id_salt(("segmented", choices.name)), |ui| {
        access::group(ui.ctx(), ui.unique_id(), Role::RadioGroup, choices.name);
        faces(ui, c, tokens, density, choices)
    })
    .inner
}

fn faces<T: PartialEq + Copy>(ui: &mut Ui, c: &ChromeStyle, tokens: &Tokens, density: Density, choices: &Choices<'_, T>) -> Option<T> {
    let Choices { current, options, availability, .. } = *choices;
    let face = metrics::segment(c, density);
    let corner = radius(tokens, c.chip_radius);
    let group = ui.unique_id();
    let galleys: Vec<_> = options.iter().map(|(_, label)| {
        egui::WidgetText::from(rich_text(tokens, *label, c.tab_font, egui::Color32::PLACEHOLDER)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button)
    }).collect();
    let widths: Vec<f32> = galleys.iter().map(|galley| (galley.size().x + face.pad_x + face.pad_x).max(face.face)).collect();
    let gaps = face.gap * options.len().saturating_sub(1) as f32;
    let width = widths.iter().sum::<f32>() + gaps + face.track_pad + face.track_pad;
    let (track, _) = ui.allocate_exact_size(Vec2::new(width, face.track()), Sense::hover());
    let line = egui::Stroke::new(c.control_stroke, colour(tokens, c.control_line));
    ui.painter().rect(track, radius(tokens, c.control_radius), colour(tokens, c.tab_track_band), line, egui::StrokeKind::Inside);
    let open = availability.open();
    let fade = if open { 1.0 } else { c.disabled_opacity };
    let selected = options.iter().position(|(value, _)| *value == current);
    let ids: Vec<Id> = (0..options.len()).map(|at| group.with(at)).collect();
    let mut chosen = None;
    let mut left = track.left() + face.track_pad;
    for (at, ((value, label), galley)) in options.iter().zip(galleys).enumerate() {
        let rect = Rect::from_min_size(egui::pos2(left, track.top() + face.track_pad), Vec2::new(widths[at], face.face));
        left += widths[at] + face.gap;
        let response = ui.interact(rect, ids[at], if open { Sense::click() } else { Sense::hover() });
        let on = *value == current;
        let ring = focus::ring(&response);
        if on {
            let edge = egui::Stroke::new(c.control_stroke, colour(tokens, c.tab_selected_line).gamma_multiply(fade));
            ui.painter().rect(rect, corner, colour(tokens, c.tab_selected_band).gamma_multiply(fade), edge, egui::StrokeKind::Inside);
        } else if open && (response.hovered() || ring) {
            ui.painter().rect_filled(rect, corner, colour(tokens, c.row_hover_band));
        }
        let live = scene::Live { hovered: response.hovered(), ring, held: !open, ..Default::default() };
        let ink = colour(tokens, scene::segment_ink(c, on, live)).gamma_multiply(fade);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        if ring {
            focus::paint_ring(ui, tokens, rect, corner, false);
        }
        access::choice(&response, label, on, availability);
        if response.clicked() && !on {
            chosen = Some(*value);
        }
    }
    if open && let Some(next) = roving(ui.ctx(), &ids, selected) {
        chosen = options.get(next).map(|(value, _)| *value);
    }
    chosen
}
