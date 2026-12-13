use app_state::layout::Change;
use scene_style::TypeRole;
use widget_models::table::{BarsMode, Choices, Density, Menu};

use app_base::ui_types::Act;
use crate::components::{self as kit_ui, Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::Segments;
use crate::menu::{self, build};

pub const BARS: &str = "Bars Behind Figures";
pub const ROW_HEIGHT: &str = "Row Height";
pub const RESET_WIDTHS: &str = "Reset Widths";
pub const COLUMNS: &str = "Columns";
pub const TABLE: &str = "Table";
pub const ROWS: &str = "Rows";
pub const DRAG: &str = "Drag To Reorder";
pub const RESET_ORDER: &str = "Reset Order";
pub const RANK_CHANGES: &str = "Rank Changes";
pub const ALWAYS: &str = "Always Shown";
pub const NAMES: &str = "Names";
pub const NOT_RECORDED: &str = widget_core::body::STATE_NOT_RECORDED;
pub const NOT_RECORDED_WHY: &str = "The recording holds this column for no row";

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
    m.boxed(taffy::Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::column(c.menu_item_gap) }, add)
}

pub fn columns(m: &mut menu::Menu<'_>, menu: &Menu, reveal: bool, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) -> bool {
    if !menu.heads {
        return true;
    }
    let c = m.kit.c;
    let id = egui::Id::new(("table columns", menu.columns.len()));
    m.separator();
    let heading = m.keyed(id.with("heading"), taffy::Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::row(m.kit.menu.gap) }, menu::Kind::Box);
    m.inside(heading, |m| {
        m.label(COLUMNS, c.group_font, c.group_ink, false);
        if menu.order_changed && m.icon_button(id.with("reset order"), Icon::Undo, RESET_ORDER, false, Availability::Open).clicked() {
            acts.push(put(menu, set, menu.choices().reset_order()));
        }
    });
    let settled = reveal && m.reveal_top(id.with("heading"));
    let list = id.with("list");
    let mut lifted = None;
    let mut rows = Vec::with_capacity(menu.columns.len());
    let top = m.prev_rect(list).map(|rect| rect.top());
    let container = m.keyed(list, build::column(0.0), menu::Kind::Box);
    m.inside(container, |m| {
        for (at, column) in menu.columns.iter().enumerate() {
            let label = &*column.label;
            let key = egui::Id::new(("table column", &*column.key));
            let (rect, handle) = line(m, key, label, column.locked, |m| {
                if column.unrecorded {
                    state_word(m, key.with("unrecorded"), (NOT_RECORDED, NOT_RECORDED_WHY));
                } else if column.cramped {
                    if let Some(true) = m.switch(key.with("kept"), false, &column_switch(label, false), Availability::Open).to {
                        acts.push(put(menu, set, menu.kept(&column.key)));
                    }
                } else if !column.locked && let Some(shown) = m.switch(key.with("shown"), column.shown, &column_switch(label, column.shown), Availability::Open).to {
                    acts.push(put(menu, set, menu.shown(&column.key, shown)));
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
                under(m, key.with("names row"), NAMES, |m| {
                    if let Some(on) = m.switch(key.with("names"), names, &names_switch(label), Availability::Open).to {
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
    settled
}

fn named<T: PartialEq + Copy>(all: &[(T, &'static str)], value: T) -> &'static str {
    all.iter().find(|(at, _)| *at == value).map_or("", |(_, label)| *label)
}

fn use_default(own: bool, label: &str) -> Option<String> {
    own.then(|| crate::popovers::use_default(label))
}

pub fn table(m: &mut menu::Menu<'_>, menu: &Menu, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act, extra: impl FnOnce(&mut menu::Menu<'_>, &mut Vec<Act>), trailing: impl FnOnce(&mut menu::Menu<'_>, &mut Vec<Act>)) {
    let c = m.kit.c;
    let id = egui::Id::new("table look");
    let (density_default, bars_default, rank_default) = menu.defaults;
    let own = menu.choices();
    m.separator();
    m.caption(if menu.heads { TABLE } else { ROWS });
    padded(m, |m| {
        if m.edited_label(id.with("height default"), ROW_HEIGHT, TypeRole::Body, c.overlay_ink, use_default(own.density.is_some(), named(&ROW_HEIGHTS, density_default)).as_deref()) {
            acts.push(put(menu, set, Choices { density: None, ..own.clone() }));
        }
        let labels: Vec<&str> = ROW_HEIGHTS.iter().map(|(_, label)| *label).collect();
        let at = ROW_HEIGHTS.iter().position(|(density, _)| *density == menu.density);
        if let Some(chosen) = m.segments(id.with("height"), &Segments::new(ROW_HEIGHT, &labels, at))
            && ROW_HEIGHTS[chosen].0 != menu.density
        {
            let density = ROW_HEIGHTS[chosen].0;
            acts.push(put(menu, set, Choices { density: (density != density_default).then_some(density), ..own.clone() }));
        }
    });
    extra(m, acts);
    if menu.ranked {
        let switched = crate::popovers::value_label_of_switch(rank_default);
        let (used, flip) = m.setting_row_edited(id.with("rank default"), RANK_CHANGES, use_default(own.rank.is_some(), switched).as_deref(), |m| m.switch(id.with("rank switch"), menu.rank, RANK_CHANGES, Availability::Open));
        if used {
            acts.push(put(menu, set, Choices { rank: None, ..own.clone() }));
        } else if let Some(on) = flip.to {
            acts.push(put(menu, set, Choices { rank: (on != rank_default).then_some(on), ..own.clone() }));
        }
    }
    if menu.bars_offered {
        padded(m, |m| {
            if m.edited_label(id.with("bars default"), BARS, TypeRole::Body, c.overlay_ink, use_default(own.bars.is_some(), named(&BARS_CHOICES, bars_default)).as_deref()) {
                acts.push(put(menu, set, Choices { bars: None, ..own.clone() }));
            }
            let labels: Vec<&str> = BARS_CHOICES.iter().map(|(_, label)| *label).collect();
            let at = BARS_CHOICES.iter().position(|(mode, _)| *mode == menu.bars);
            if let Some(chosen) = m.segments(id.with("bars"), &Segments::new(BARS, &labels, at))
                && BARS_CHOICES[chosen].0 != menu.bars
            {
                let bars = BARS_CHOICES[chosen].0;
                acts.push(put(menu, set, Choices { bars: (bars != bars_default).then_some(bars), ..own.clone() }));
            }
        });
    }
    trailing(m, acts);
    if menu.widths_set && padded(m, |m| m.boxed(build::row(0.0), |m| m.button_as(id.with("widths"), Kind::Secondary, Size::Small, None, RESET_WIDTHS, true))).clicked() {
        acts.push(put(menu, set, menu.choices().fitted()));
    }
}

fn line(m: &mut menu::Menu<'_>, id: egui::Id, label: &str, locked: bool, controls: impl FnOnce(&mut menu::Menu<'_>)) -> (Option<egui::Rect>, Option<egui::Response>) {
    let rect = m.prev_rect(id);
    let (handle, ()) = m.setting_row_with(
        id,
        label,
        false,
        |m| {
            if locked {
                m.status_icon(id.with("locked"), Icon::Lock, ALWAYS);
                return None;
            }
            let handle = m.grip(id.with("grip"), &drag_handle(label), Availability::Open);
            if handle.hovered() || handle.dragged() {
                handle.ctx.set_cursor_icon(if handle.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            Some(kit_ui::reason_tip(handle, &m.kit, DRAG))
        },
        controls,
    );
    (rect, handle)
}

fn state_word(m: &mut menu::Menu<'_>, id: egui::Id, (word, why): (&'static str, &'static str)) {
    let ink = m.kit.c.overlay_quiet_ink;
    let (response, ()) = m.hit(id, menu::Look::Bare, egui::Sense::hover() | egui::Sense::focusable_noninteractive(), build::centred(build::row(0.0)), |m, _| m.text(word, TypeRole::Body, ink));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, word));
    kit_ui::reason_tip(response, &m.kit, why);
}

fn under(m: &mut menu::Menu<'_>, id: egui::Id, label: &str, controls: impl FnOnce(&mut menu::Menu<'_>)) {
    let hit = m.kit.icon_button().hit;
    m.setting_row_with(id, label, true, |m| m.space_x(hit), controls);
}
