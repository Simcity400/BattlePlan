use app_state::layout::Change;
use egui::{Ui, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use widget_table::{BarsMode, Choices, Density, Menu};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};

pub const BARS: &str = "Bars behind figures";
pub const ROW_HEIGHT: &str = "Row height";
pub const FIT_ALL: &str = "Fit all columns";
pub const RESET_WIDTHS: &str = "Reset widths";
pub const COLUMNS: &str = "Columns";
pub const RESET_ORDER: &str = "Reset to default order";
pub const RANK: &str = "Rank";
pub const NAMES: &str = "Names";
pub const UP: &str = "Up";
pub const DOWN: &str = "Down";

pub const BARS_CHOICES: [(BarsMode, &str); 3] = [(BarsMode::All, "Every column"), (BarsMode::Sorted, "Sorted column"), (BarsMode::Off, "Off")];
pub const ROW_HEIGHTS: [(Density, &str); 3] = [(Density::Compact, "Compact"), (Density::Normal, "Default"), (Density::Comfortable, "Comfortable")];

pub fn rank_switch(shown: bool) -> &'static str {
    if shown { "Hide Rank column" } else { "Show Rank column" }
}

pub fn column_switch(label: &str, shown: bool) -> String {
    if shown { format!("Hide {label}") } else { format!("Show {label}") }
}

pub fn names_switch(label: &str) -> String {
    format!("Show names for {label}")
}

pub fn move_up(label: &str) -> String {
    format!("Move {label} up")
}

pub fn move_down(label: &str) -> String {
    format!("Move {label} down")
}

pub fn options(ui: &mut Ui, kit: &Kit, menu: &Menu, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = &kit.c;
    let put = |choices: Choices| set(Change::Table(crate::table_choices::chosen(&menu.with(choices))));
    ui.add_space(c.popover_gap);
    kit_ui::group(ui, kit, BARS);
    kit_ui::tabs(ui, kit, |ui| {
        for (mode, label) in BARS_CHOICES {
            if kit_ui::tab(ui, kit, menu.bars == mode, label).clicked() && menu.bars != mode {
                acts.push(put(Choices { bars: Some(mode), ..menu.choices().clone() }));
            }
        }
    });
    ui.add_space(c.popover_compact_pad);
    kit_ui::group(ui, kit, ROW_HEIGHT);
    kit_ui::tabs(ui, kit, |ui| {
        for (density, label) in ROW_HEIGHTS {
            if kit_ui::tab(ui, kit, menu.density == density, label).clicked() && menu.density != density {
                acts.push(put(Choices { density: Some(density), ..menu.choices().clone() }));
            }
        }
    });
    ui.add_space(c.popover_compact_pad);
    ui.horizontal_wrapped(|ui| {
        let fit = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, FIT_ALL).clicked();
        let reset = menu.widths_set && kit_ui::button(ui, kit, Kind::Secondary, Size::Small, RESET_WIDTHS).clicked();
        if (fit || reset) && menu.widths_set {
            acts.push(put(menu.choices().fitted()));
        }
    });
    ui.add_space(c.popover_compact_pad);
    ui.horizontal(|ui| {
        kit_ui::group(ui, kit, COLUMNS);
        if menu.order_changed {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, RESET_ORDER).clicked() {
                    acts.push(put(menu.choices().reset_order()));
                }
            });
        }
    });
    line(ui, kit, RANK, |ui| {
        let mut on = menu.rank;
        if kit_ui::switch(ui, kit, &mut on, rank_switch(menu.rank)).changed() {
            acts.push(put(Choices { rank: Some(on), ..menu.choices().clone() }));
        }
    });
    let last = menu.columns.len().saturating_sub(1);
    for (at, column) in menu.columns.iter().enumerate() {
        let label = &*column.label;
        line(ui, kit, label, |ui| {
            let mut shown = column.shown;
            let eye = ui.add_enabled_ui(!column.locked, |ui| kit_ui::switch(ui, kit, &mut shown, &column_switch(label, column.shown))).inner;
            if eye.changed() {
                acts.push(put(menu.choices().shown_as(&column.key, shown)));
            }
            if step(ui, kit, DOWN, &move_down(label), at < last).clicked() {
                acts.push(put(menu.moved(&column.key, 1)));
            }
            if step(ui, kit, UP, &move_up(label), at > 0).clicked() {
                acts.push(put(menu.moved(&column.key, -1)));
            }
        });
        if let Some(names) = column.names {
            under(ui, kit, NAMES, |ui| {
                let mut on = names;
                if kit_ui::switch(ui, kit, &mut on, &names_switch(label)).changed() {
                    acts.push(put(menu.choices().named_as(&column.key, on)));
                }
            });
        }
    }
}

fn step(ui: &mut Ui, kit: &Kit, caption: &str, name: &str, enabled: bool) -> egui::Response {
    let response = ui.add_enabled_ui(enabled, |ui| kit_ui::button(ui, kit, Kind::Secondary, Size::Small, caption)).inner;
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    response
}

fn line(ui: &mut Ui, kit: &Kit, label: &str, controls: impl FnOnce(&mut Ui)) {
    row(ui, kit, 0.0, kit.text(label, TypeRole::Body, kit.c.overlay_ink), controls);
}

fn under(ui: &mut Ui, kit: &Kit, label: &str, controls: impl FnOnce(&mut Ui)) {
    row(ui, kit, kit.c.menu_row_gap, kit.text(label, TypeRole::Label, kit.c.overlay_quiet_ink), controls);
}

fn row(ui: &mut Ui, kit: &Kit, indent: f32, label: egui::RichText, controls: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), kit.c.row_height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        controls(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(indent);
            ui.add(egui::Label::new(label).truncate());
        });
    });
}
