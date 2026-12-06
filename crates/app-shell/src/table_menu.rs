use app_state::layout::Change;
use egui::{Ui, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use widget_table::{BarsMode, Choices, Density, Menu};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::{self, Icon};

pub const BARS: &str = "Bars Behind Figures";
pub const ROW_HEIGHT: &str = "Row Height";
pub const RESET_WIDTHS: &str = "Reset Widths";
pub const COLUMNS: &str = "Columns";
pub const TABLE: &str = "Table";
pub const ROWS: &str = "Rows";
pub const DRAG: &str = "Drag To Reorder";
pub const RESET_ORDER: &str = "Reset Order";
pub const RANK_CHANGES: &str = "Rank Changes";
pub const ALWAYS: &str = "Always";
pub const NAMES: &str = "Names";

pub const BARS_CHOICES: [(BarsMode, &str); 3] = [(BarsMode::All, "Every Column"), (BarsMode::Sorted, "Sorted Column"), (BarsMode::Off, "Off")];
pub const ROW_HEIGHTS: [(Density, &str); 3] = [(Density::Compact, "Compact"), (Density::Normal, "Default"), (Density::Comfortable, "Comfortable")];

pub fn column_switch(label: &str, shown: bool) -> String {
    if shown { format!("Hide {label}") } else { format!("Show {label}") }
}

pub fn names_switch(label: &str) -> String {
    format!("Show Names For {label}")
}

pub fn drag_handle(label: &str) -> String {
    format!("Move {label}")
}

fn put(menu: &Menu, set: &dyn Fn(Change) -> Act, choices: Choices) -> Act {
    set(Change::Table(crate::table_choices::chosen(&menu.with(choices))))
}

pub fn columns(ui: &mut Ui, kit: &Kit, menu: &Menu, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    if !menu.heads {
        return;
    }
    let c = &kit.c;
    kit_ui::menu_separator(ui, kit);
    ui.horizontal(|ui| {
        kit_ui::group(ui, kit, COLUMNS);
        if menu.order_changed {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, RESET_ORDER).clicked() {
                    acts.push(put(menu, set, menu.choices().reset_order()));
                }
            });
        }
    });
    ui.label(kit.text(DRAG, TypeRole::Label, c.overlay_quiet_ink));
    let mut rows = Vec::with_capacity(menu.columns.len());
    let mut lifted = None;
    for (at, column) in menu.columns.iter().enumerate() {
        let label = &*column.label;
        let (rect, handle) = line(ui, kit, label, Some(!column.locked), |ui| {
            if column.locked {
                ui.label(kit.text(ALWAYS, TypeRole::Label, c.overlay_quiet_ink));
            } else {
                let mut shown = column.shown;
                if kit_ui::switch(ui, kit, &mut shown, &column_switch(label, column.shown)).changed() {
                    acts.push(put(menu, set, menu.shown(&column.key, shown)));
                }
            }
        });
        rows.push(rect);
        if let Some(handle) = handle {
            if handle.dragged() || handle.drag_stopped() {
                lifted = Some((at, handle.drag_stopped()));
            }
            if handle.has_focus() {
                let (up, down) = ui.input_mut(|input| (input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp), input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown)));
                if up {
                    acts.push(put(menu, set, menu.moved(&column.key, -1)));
                }
                if down {
                    acts.push(put(menu, set, menu.moved(&column.key, 1)));
                }
            }
        }
        if let Some(names) = column.names {
            under(ui, kit, NAMES, |ui| {
                let mut on = names;
                if kit_ui::switch(ui, kit, &mut on, &names_switch(label)).changed() {
                    acts.push(put(menu, set, menu.choices().named_as(&column.key, on)));
                }
            });
        }
    }
    if let (Some((from, dropped)), Some(pointer), Some(last)) = (lifted, ui.ctx().pointer_interact_pos(), rows.last().copied()) {
        let gap = rows.iter().filter(|rect| rect.center().y < pointer.y).count();
        let to = if gap > from { gap - 1 } else { gap };
        let floor = menu.columns.iter().take_while(|column| column.locked).count();
        if dropped && to != from {
            acts.push(put(menu, set, menu.placed(&menu.columns[from].key, to)));
        } else if to != from && gap >= floor {
            let y = rows.get(gap).map_or(last.bottom(), |rect| rect.top());
            ui.painter().hline(last.x_range(), y, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)));
        }
    }
}

pub fn table(ui: &mut Ui, kit: &Kit, menu: &Menu, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act, extra: impl FnOnce(&mut Ui, &mut Vec<Act>)) {
    let c = &kit.c;
    kit_ui::menu_separator(ui, kit);
    kit_ui::group(ui, kit, if menu.heads { TABLE } else { ROWS });
    ui.label(kit.text(ROW_HEIGHT, TypeRole::Body, c.overlay_ink));
    kit_ui::tabs(ui, kit, |ui| {
        for (density, label) in ROW_HEIGHTS {
            if kit_ui::tab(ui, kit, menu.density == density, label).clicked() && menu.density != density {
                acts.push(put(menu, set, Choices { density: Some(density), ..menu.choices().clone() }));
            }
        }
    });
    extra(ui, acts);
    if menu.ranked {
        line(ui, kit, RANK_CHANGES, None, |ui| {
            let mut on = menu.rank;
            if kit_ui::switch(ui, kit, &mut on, RANK_CHANGES).changed() {
                acts.push(put(menu, set, Choices { rank: Some(on), ..menu.choices().clone() }));
            }
        });
    }
    if menu.bars_offered {
        ui.add_space(c.popover_compact_pad);
        ui.label(kit.text(BARS, TypeRole::Body, c.overlay_ink));
        kit_ui::tabs(ui, kit, |ui| {
            for (mode, label) in BARS_CHOICES {
                if kit_ui::tab(ui, kit, menu.bars == mode, label).clicked() && menu.bars != mode {
                    acts.push(put(menu, set, Choices { bars: Some(mode), ..menu.choices().clone() }));
                }
            }
        });
    }
    if menu.widths_set {
        ui.add_space(c.popover_compact_pad);
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, RESET_WIDTHS).clicked() {
            acts.push(put(menu, set, menu.choices().fitted()));
        }
    }
}

fn line(ui: &mut Ui, kit: &Kit, label: &str, grip: Option<bool>, controls: impl FnOnce(&mut Ui)) -> (egui::Rect, Option<egui::Response>) {
    let c = &kit.c;
    let inner = ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), c.row_height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        controls(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let Some(movable) = grip else {
                ui.add(egui::Label::new(kit.text(label, TypeRole::Body, c.overlay_ink)).truncate());
                return None;
            };
            let glyph = c.menu_icon_size;
            let (rect, handle) = ui.allocate_exact_size(egui::vec2(glyph, glyph), if movable { egui::Sense::click_and_drag() } else { egui::Sense::hover() });
            let ink = if movable { kit.ink(c.overlay_quiet_ink) } else { kit.faded(c.overlay_quiet_ink, c.disabled_opacity) };
            icons::paint(ui.painter(), rect, Icon::Grip, ink);
            if movable {
                handle.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, drag_handle(label)));
                if handle.hovered() || handle.dragged() {
                    ui.ctx().set_cursor_icon(if handle.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                }
            }
            ui.add(egui::Label::new(kit.text(label, TypeRole::Body, c.overlay_ink)).truncate());
            movable.then_some(handle)
        })
        .inner
    });
    (inner.response.rect, inner.inner)
}

fn under(ui: &mut Ui, kit: &Kit, label: &str, controls: impl FnOnce(&mut Ui)) {
    let c = &kit.c;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), c.row_height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        controls(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(c.menu_row_gap + c.menu_icon_size);
            ui.add(egui::Label::new(kit.text(label, TypeRole::Label, c.overlay_quiet_ink)).truncate());
        });
    });
}
