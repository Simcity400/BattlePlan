use egui::{Sense, Ui, UiBuilder};
use viewer_runtime::map_frame::{self, Ended, Lay, Shown, Slot, Surface};

mod export;
mod frame;
mod hud;
mod notices;
#[cfg(test)]
mod tests;

fn half(value: f32) -> f32 {
    f32::midpoint(value, 0.0)
}

fn twice(value: f32) -> f32 {
    value + value
}

pub fn install() {
    map_frame::register(run);
    viewer_runtime::export_marks::register(export::paint);
}

fn run(ctx: &egui::Context, raw: egui::RawInput, surface: &mut dyn Surface) -> egui::FullOutput {
    ctx.run_ui(raw, |ui| {
        let ended = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let ctx = ui.ctx().clone();
                let room = ui.available_rect_before_wrap();
                let shown = surface.turn(&ctx, room, &mut Room { ui: &mut *ui });
                show(ui, shown)
            })
            .inner;
        surface.finish(ui.ctx(), ended);
    })
}

struct Room<'u> {
    ui: &'u mut Ui,
}

impl Lay for Room<'_> {
    fn slot(&mut self, size: egui::Vec2) -> Slot {
        let (rect, response) = self.ui.allocate_exact_size(size, Sense::click_and_drag());
        Slot {
            id: response.id,
            rect,
            interact_rect: response.interact_rect,
            layer: response.layer_id,
            hovered: response.hovered(),
            hover_pos: response.hover_pos(),
            pointer_pos: response.interact_pointer_pos(),
            clicked: response.clicked(),
            dragged: response.dragged(),
            drag_started: response.drag_started(),
            drag_stopped: response.drag_stopped(),
            middle_dragged: response.dragged_by(egui::PointerButton::Middle),
            drag_delta: response.drag_delta(),
            pressed_on: response.is_pointer_button_down_on(),
        }
    }

    fn access(&mut self, id: egui::Id, bounds: egui::Rect, parent: egui::Id) {
        drop(self.ui.new_child(UiBuilder::new().id(id).max_rect(bounds).accessibility_parent(parent)));
    }
}

fn show(ui: &mut Ui, shown: Shown<'_>) -> Ended {
    match shown {
        Shown::Nothing => Ended::default(),
        Shown::Error { text, ink } => {
            ui.centered_and_justified(|ui| {
                ui.colored_label(ink, text);
            });
            Ended::default()
        }
        Shown::Waiting { held, spinner } => {
            if let Some(texture) = held {
                let rect = ui.available_rect_before_wrap();
                ui.put(rect, egui::Image::new((texture, rect.size())));
            } else if spinner {
                ui.centered_and_justified(|ui| {
                    ui.spinner();
                });
            }
            Ended::default()
        }
        Shown::Opening { spinner, look } => {
            if spinner {
                frame::opening(ui, look);
            }
            Ended::default()
        }
        Shown::Failed { title, error, look, reduced } => {
            frame::failed(ui, title, &error, look, reduced);
            Ended::default()
        }
        Shown::Map(map) => frame::map(ui, *map),
    }
}
