use app_state::layout::Change;
use egui::{WidgetInfo, WidgetType};
use scene_style::TypeRole;
use widget_models::table::{BarsMode, Choices, Density, Menu};

use app_base::ui_types::Act;
use crate::components::{Kind, Size};
use crate::icons::Icon;
use crate::menu::{self, Look, build};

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

fn padded<R>(m: &mut menu::Menu<'_>, add: impl FnOnce(&mut menu::Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(taffy::Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(c.menu_item_gap) }, add)
}

pub fn columns(m: &mut menu::Menu<'_>, menu: &Menu, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    if !menu.heads {
        return;
    }
    let c = m.kit.c;
    let id = egui::Id::new(("table columns", menu.columns.len()));
    m.separator();
    m.boxed(taffy::Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(c.menu_row_gap) }, |m| {
        m.label(COLUMNS, c.group_font, c.group_ink, false);
        if menu.order_changed && m.button_as(id.with("reset order"), Kind::Quiet, Size::Small, None, RESET_ORDER, true).clicked() {
            acts.push(put(menu, set, menu.choices().reset_order()));
        }
    });
    padded(m, |m| m.note(DRAG));
    let list = id.with("list");
    let mut lifted = None;
    let mut rows = Vec::with_capacity(menu.columns.len());
    let top = m.prev_rect(list).map(|rect| rect.top());
    m.hit(list, Look::Bare, egui::Sense::hover(), build::column(0.0), |m, _| {
        for (at, column) in menu.columns.iter().enumerate() {
            let label = &*column.label;
            let key = egui::Id::new(("table column", &*column.key));
            let (rect, handle) = line(m, key, label, Some(!column.locked), |m| {
                if column.locked {
                    m.text(ALWAYS, TypeRole::Label, m.kit.c.overlay_quiet_ink);
                } else {
                    let mut shown = column.shown;
                    if m.switch(key.with("shown"), &mut shown, &column_switch(label, column.shown)).changed() {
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
                    let (up, down) = handle.ctx.input_mut(|input| (input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp), input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown)));
                    if up {
                        acts.push(put(menu, set, menu.moved(&column.key, -1)));
                    }
                    if down {
                        acts.push(put(menu, set, menu.moved(&column.key, 1)));
                    }
                }
            }
            if let Some(names) = column.names {
                under(m, NAMES, |m| {
                    let mut on = names;
                    if m.switch(key.with("names"), &mut on, &names_switch(label)).changed() {
                        acts.push(put(menu, set, menu.choices().named_as(&column.key, on)));
                    }
                });
            }
        }
        let ctx = m.ctx();
        if let (Some((from, dropped)), Some(pointer), Some(top)) = (lifted, ctx.pointer_interact_pos(), top) {
            let shown: Vec<egui::Rect> = rows.iter().flatten().copied().collect();
            let gap = shown.iter().filter(|rect| rect.center().y < pointer.y).count();
            let to = if gap > from { gap - 1 } else { gap };
            let floor = menu.columns.iter().take_while(|column| column.locked).count();
            if dropped && to != from {
                acts.push(put(menu, set, menu.placed(&menu.columns[from].key, to)));
            } else if to != from && gap >= floor
                && let Some(last) = shown.last()
            {
                let y = shown.get(gap).map_or(last.bottom(), |rect| rect.top());
                m.marker(y - top, c.focus_stroke, c.focus_line);
            }
        }
    });
}

pub fn table(m: &mut menu::Menu<'_>, menu: &Menu, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act, extra: impl FnOnce(&mut menu::Menu<'_>, &mut Vec<Act>)) {
    let c = m.kit.c;
    let id = egui::Id::new("table look");
    m.separator();
    m.caption(if menu.heads { TABLE } else { ROWS });
    padded(m, |m| {
        m.label(ROW_HEIGHT, TypeRole::Body, c.overlay_ink, false);
        let labels: Vec<&str> = ROW_HEIGHTS.iter().map(|(_, label)| *label).collect();
        let at = ROW_HEIGHTS.iter().position(|(density, _)| *density == menu.density);
        if let Some(chosen) = m.named(id.with("height"), egui::accesskit::Role::Group, ROW_HEIGHT, |m| m.segments(id.with("height"), &labels, &[], at, false))
            && ROW_HEIGHTS[chosen].0 != menu.density
        {
            acts.push(put(menu, set, Choices { density: Some(ROW_HEIGHTS[chosen].0), ..menu.choices().clone() }));
        }
    });
    extra(m, acts);
    if menu.ranked {
        line(m, id.with("rank"), RANK_CHANGES, None, |m| {
            let mut on = menu.rank;
            if m.switch(id.with("rank switch"), &mut on, RANK_CHANGES).changed() {
                acts.push(put(menu, set, Choices { rank: Some(on), ..menu.choices().clone() }));
            }
        });
    }
    if menu.bars_offered {
        padded(m, |m| {
            m.label(BARS, TypeRole::Body, c.overlay_ink, false);
            let labels: Vec<&str> = BARS_CHOICES.iter().map(|(_, label)| *label).collect();
            let at = BARS_CHOICES.iter().position(|(mode, _)| *mode == menu.bars);
            if let Some(chosen) = m.named(id.with("bars"), egui::accesskit::Role::Group, BARS, |m| m.segments(id.with("bars"), &labels, &[], at, false))
                && BARS_CHOICES[chosen].0 != menu.bars
            {
                acts.push(put(menu, set, Choices { bars: Some(BARS_CHOICES[chosen].0), ..menu.choices().clone() }));
            }
        });
    }
    if menu.widths_set && padded(m, |m| m.boxed(build::row(0.0), |m| m.button_as(id.with("widths"), Kind::Secondary, Size::Small, None, RESET_WIDTHS, true))).clicked() {
        acts.push(put(menu, set, menu.choices().fitted()));
    }
}

fn line(m: &mut menu::Menu<'_>, id: egui::Id, label: &str, grip: Option<bool>, controls: impl FnOnce(&mut menu::Menu<'_>)) -> (Option<egui::Rect>, Option<egui::Response>) {
    let c = m.kit.c;
    let rect = m.prev_rect(id);
    let style = taffy::Style { min_size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.row_height) }, padding: build::pad(c.menu_row_pad_x, 0.0), ..build::row(c.menu_row_gap) };
    let (_, handle) = m.hit(id, Look::Bare, egui::Sense::hover(), style, |m, _| {
        let handle = grip.and_then(|movable| {
            let sense = if movable { egui::Sense::click_and_drag() } else { egui::Sense::hover() };
            let (handle, ()) = m.hit(id.with("grip"), Look::Ghost { danger: false }, sense, build::fixed(c.menu_icon_size, c.menu_icon_size), |m, _| {
                m.icon(Icon::Grip, c.menu_icon_size, c.overlay_quiet_ink, !movable);
            });
            if !movable {
                return None;
            }
            handle.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, drag_handle(label)));
            if handle.hovered() || handle.dragged() {
                handle.ctx.set_cursor_icon(if handle.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            Some(handle)
        });
        m.label(label, TypeRole::Body, c.overlay_ink, false);
        controls(m);
        handle
    });
    (rect, handle)
}

fn under(m: &mut menu::Menu<'_>, label: &str, controls: impl FnOnce(&mut menu::Menu<'_>)) {
    let c = m.kit.c;
    let style = taffy::Style { min_size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.row_height) }, padding: taffy::Rect { left: taffy::prelude::length(c.menu_row_pad_x + c.menu_row_gap + c.menu_icon_size), right: taffy::prelude::length(c.menu_row_pad_x), top: taffy::prelude::length(0.0), bottom: taffy::prelude::length(0.0) }, ..build::row(c.menu_row_gap) };
    m.boxed(style, |m| {
        m.label(label, TypeRole::Label, c.overlay_quiet_ink, false);
        controls(m);
    });
}
