use egui::{Rect, Ui};
use viewer_runtime::map_frame::{Diagnostics, Look, Notices};

fn plate_rect(clip: Rect, points: f32, look: &Look) -> Rect {
    let inset = look.sizes.notice_inset * points;
    Rect::from_min_size(
        clip.min + egui::vec2(inset, inset),
        egui::vec2((clip.width() - crate::twice(inset)).max(1.0), (clip.height() * look.sizes.notice_height_ratio).max(1.0)),
    )
}

fn scale_style(style: &mut egui::Style, points: f32) {
    for font in style.text_styles.values_mut() {
        font.size *= points;
    }
    let spacing = &mut style.spacing;
    spacing.item_spacing *= points;
    spacing.button_padding *= points;
    spacing.interact_size *= points;
    spacing.icon_width *= points;
    spacing.icon_width_inner *= points;
    spacing.icon_spacing *= points;
    spacing.indent *= points;
    let scroll = &mut spacing.scroll;
    scroll.bar_width *= points;
    scroll.bar_inner_margin *= points;
    scroll.bar_outer_margin *= points;
    scroll.floating_width *= points;
    scroll.floating_allocated_width *= points;
    scroll.handle_min_length *= points;
}

pub(crate) fn plate<R>(ui: &mut Ui, clip: Rect, id: impl std::hash::Hash + std::fmt::Debug, points: f32, look: &Look, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let rect = plate_rect(clip, points, look);
    let sizes = look.sizes;
    let mut overlay = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    overlay.set_clip_rect(clip);
    scale_style(overlay.style_mut(), points);
    let visuals = overlay.visuals_mut();
    visuals.override_text_color = Some(look.ink);
    visuals.weak_text_color = Some(look.quiet_ink);
    visuals.warn_fg_color = look.warning_ink;
    visuals.error_fg_color = look.error_ink;
    egui::Frame::new()
        .fill(look.plate)
        .stroke(egui::Stroke::new(1.0 * points, look.border))
        .corner_radius(egui::CornerRadius::same((sizes.notice_radius * points).round() as u8))
        .inner_margin(egui::Margin::same(sizes.notice_pad.round() as i8) * points)
        .show(&mut overlay, |ui| add(ui, (rect.height() - sizes.notice_list_reserve * points).max(sizes.notice_list_min_height * points)))
        .inner
}

pub(crate) fn show(ui: &mut Ui, clip: Rect, points: f32, look: &Look, notices: &Notices) -> bool {
    plate(ui, clip, "diagnostics", points, look, |ui, height| {
        if notices.loading {
            ui.spinner();
        }
        notices.diagnostics.as_ref().is_some_and(|diagnostics| diagnostics_list(ui, diagnostics, height))
    })
}

fn diagnostics_list(ui: &mut Ui, diagnostics: &Diagnostics, max_height: f32) -> bool {
    let warning = ui.visuals().warn_fg_color;
    for (lead, text) in &diagnostics.warned {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(warning, lead);
            ui.colored_label(warning, text);
        });
    }
    if let Some(software) = diagnostics.software {
        ui.colored_label(warning, software);
    }
    for line in &diagnostics.lines {
        ui.weak(line);
    }
    if diagnostics.warnings.is_empty() {
        return false;
    }
    let (limits, copy) = ui
        .horizontal(|ui| {
            (
                ui.small_button(format!("{} Data Limitations", diagnostics.warnings.len())).clicked(),
                ui.small_button(chrome_controls::status::COPY_DETAILS).clicked(),
            )
        })
        .inner;
    if copy {
        ui.ctx().copy_text(diagnostics.warnings.join("\n"));
    }
    if diagnostics.open != limits {
        warning_list(ui, &diagnostics.warnings, max_height);
    }
    limits
}

fn warning_list(ui: &mut Ui, warnings: &[String], max_height: f32) {
    egui::ScrollArea::vertical().max_height(max_height).show(ui, |ui| {
        let colour = ui.visuals().warn_fg_color;
        for warning in warnings {
            ui.colored_label(colour, warning);
        }
    });
}
