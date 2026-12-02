use egui;
use std::collections::BTreeMap;

pub fn warning_list(ui: &mut egui::Ui, warnings: &[String], max_height: f32) {
    egui::ScrollArea::vertical()
        .max_height(max_height)
        .show(ui, |ui| {
            let color = ui.visuals().warn_fg_color;
            for warning in warnings {
                ui.colored_label(color, warning);
            }
        });
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::*;
    pub fn assert_diagnostics(collect: impl FnOnce() -> Vec<String>, expected: &[String]) {
        let ctx = egui::Context::default();
        let warnings = collect();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| warning_list(ui, &warnings, 800.0),
        );
        output.textures_delta.clear();
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.as_str()),
                _ => None,
            })
            .collect();
        for line in expected {
            assert!(warnings.contains(line), "missing reported warning: {line}");
            assert!(
                labels.contains(&line.as_str()),
                "missing painted warning: {line}"
            );
        }
    }
}

pub fn tooltip_warning_lines(
    refused: &BTreeMap<String, usize>,
) -> impl Iterator<Item = String> + '_ {
    refused
        .iter()
        .map(|(reason, count)| format!("Tooltip: {count} × {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warning_list_uses_visuals_warn_fg_color() {
        let ctx = egui::Context::default();
        let expected = egui::Color32::from_rgb(34, 211, 238);
        ctx.all_styles_mut(|style| style.visuals.warn_fg_color = expected);
        let warnings = vec!["synthetic warning".to_owned()];
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))),
                ..Default::default()
            },
            |ui| warning_list(ui, &warnings, 200.0),
        );
        output.textures_delta.clear();
        let colors: Vec<egui::Color32> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "synthetic warning" => {
                    text.galley.job.sections.first().map(|section| section.format.color)
                }
                _ => None,
            })
            .collect();
        assert_eq!(colors, vec![expected]);
    }
}

