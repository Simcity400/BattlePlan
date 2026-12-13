use chrome_controls::status;
use egui::{Rect, Ui, UiBuilder};
use viewer_runtime::map_frame::{Cover, Ended, Frame, Look, Picture};

pub(crate) fn opening(ui: &mut Ui, look: &Look) {
    ui.vertical_centered(|ui| {
        ui.add_space(look.sizes.opening_drop);
        ui.spinner();
    });
}

pub(crate) fn failed(ui: &mut Ui, title: &str, error: &str, look: &(scene_style::Tokens, scene_style::FamilyStyles), reduced: bool) {
    let (tokens, styles) = (&look.0, &look.1);
    let shown = status::failure(title, "", error);
    let hooks = status::Hooks { reduced, ..status::Hooks::plain() };
    let press = status::status(ui, status::Theme::of(styles, tokens), egui::Id::new("viewer map failed"), &shown, status::Layout::Plate, &hooks);
    if let (Some(status::Press::Copy), Some(details)) = (press, shown.details) {
        ui.ctx().copy_text(details.to_owned());
    }
}

fn spinner_at(ui: &mut Ui, centre: egui::Pos2, look: &Look) {
    ui.put(Rect::from_center_size(centre, egui::Vec2::splat(look.sizes.spinner_box)), egui::Spinner::new());
}

pub(crate) fn map(ui: &mut Ui, frame: Frame) -> Ended {
    let Frame { rect, look, picture, spinner, drag_box, over, cover, corner } = frame;
    let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    let corners = viewer_runtime::map_frame::top_left(corner);
    match picture {
        Some(Picture::Map(texture)) if corners == egui::CornerRadius::ZERO => {
            ui.painter().image(texture, rect, uv, egui::Color32::WHITE);
        }
        Some(Picture::Map(texture)) => {
            ui.painter().add(egui::epaint::RectShape::filled(rect, corners, egui::Color32::WHITE).with_texture(texture, uv));
        }
        Some(Picture::Held(texture)) => {
            ui.put(rect, egui::Image::new((texture, rect.size())).corner_radius(corners));
        }
        None => {}
    }
    if spinner {
        spinner_at(ui, rect.center(), &look);
    }
    if let Some((drag, stroke)) = drag_box {
        ui.painter().with_clip_rect(rect).rect_stroke(drag, 0.0, stroke, egui::StrokeKind::Middle);
    }
    let map_painter = ui.painter().clone();
    let covering = |cover: Rect| if cover.min == rect.min { corners } else { egui::CornerRadius::ZERO };
    let apart = over.as_ref().and_then(|over| over.apart);
    let mut apart_ui = apart.map(|layer| ui.new_child(UiBuilder::new().layer_id(layer).max_rect(ui.max_rect())));
    let ui = match apart_ui.as_mut() {
        Some(child) => child,
        None => ui,
    };
    let mut ended = Ended::default();
    if let Some(over) = &over {
        if let Some(notices) = &over.notices {
            ended.limits = crate::notices::show(ui, rect.intersect(ui.clip_rect()), over.points, &look, notices);
        }
        if let Some(hud) = &over.hud {
            crate::hud::paint(ui, rect.intersect(ui.clip_rect()), over.points, hud, &look);
        }
    }
    ended.apart = apart
        .and_then(|layer| ui.ctx().graphics_mut(|graphics| graphics.get_mut(layer).map(std::mem::take)))
        .map(|list| list.all_entries().cloned().collect())
        .unwrap_or_default();
    match cover {
        Some(Cover::Loading { canvas, spinner }) => {
            let cover = rect.intersect(ui.clip_rect());
            map_painter.rect_filled(cover, covering(cover), canvas.unwrap_or(ui.visuals().panel_fill));
            if spinner {
                spinner_at(ui, cover.center(), &look);
            }
        }
        Some(Cover::Revealing { canvas, left }) => {
            let cover = rect.intersect(ui.clip_rect());
            map_painter.rect_filled(cover, covering(cover), canvas.unwrap_or(ui.visuals().panel_fill).gamma_multiply(left));
        }
        None => {}
    }
    ended
}
