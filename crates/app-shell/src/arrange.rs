use std::collections::BTreeMap;

use app_state::app::{App, AppEvent};
use app_state::frame::{Frames, FramesEvent, Popover};
use app_state::layout::{Change, Countries, Group, OptionEntry, OptionKind, OptionValue, Placement, PlacementId, TimeKind, TimeMode, ViewEntry, ViewRef};
use app_state::pages::{Edit, PageTask, PagesEvent, Panel, SaveAs, Shift};
use egui::{Id, Order, Ui, Vec2};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Mark, Size};

pub const EDIT: &str = "Edit layout";
pub const DONE: &str = "Done";
pub const DISCARD: &str = "Discard";
pub const RESET: &str = "Reset";
pub const ADD_WIDGET: &str = "Add widget";
pub const ADD_PAGE: &str = "Add page";
pub const PAGE_MENU: &str = "Page";
pub const LAYOUT_MENU: &str = "Layout";
pub const RENAME: &str = "Rename page…";
pub const DELETE_PAGE: &str = "Delete page…";
pub const RESET_PAGES: &str = "Reset all pages…";
pub const SAVE_NEW: &str = "Save as a new layout";
pub const CANCEL: &str = "Cancel";
pub const CONFIRM_DELETE: &str = "Delete page";
pub const UNDO: &str = "Undo";
pub const CLOSE: &str = "Close settings";
pub const CLOSE_PICKER: &str = "Done adding";
pub const CONFIRM_DISCARD: &str = "Discard changes";
pub const CONFIRM_RESET: &str = "Reset layout";
pub const ADD: &str = "Add";
pub const FIND_VIEW: &str = "Find a widget";
pub const NAME: &str = "Name";
pub const SAVE: &str = "Save";
pub const RESET_WIDGET: &str = "Reset widget";
pub const REMOVE: &str = "Remove widget";
pub const ADD_BELOW: &str = "Add below";
pub const TITLE: &str = "Title";
pub const ZOOM: &str = "Zoom %";
pub const READS: &str = "Campaign read";
pub const NOT_AVAILABLE: &str = "Not available";
pub const NARROWER: &str = "Narrower";
pub const WIDER: &str = "Wider";
pub const SHORTER: &str = "Shorter";
pub const TALLER: &str = "Taller";
pub const MOVE_OR_RESIZE: &str = "Move or resize";
pub const RESIZE: &str = "Resize";
const CANCELLED: &str = "drag cancelled";
const TRAVEL: &str = "drag travel";

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub placement: PlacementId,
    pub title: String,
    pub rect: egui::Rect,
}

pub fn editing(app: &App) -> Option<(&[Placement], &Panel)> {
    match app.pages().edit(app.pages().shown()) {
        Edit::Editing { draft, panel } => Some((draft.as_slice(), panel)),
        Edit::Viewing => None,
    }
}

fn pages(event: PagesEvent) -> Act {
    Act::App(AppEvent::Pages(event))
}

fn frames(event: FramesEvent) -> Act {
    Act::App(AppEvent::Frames(event))
}

pub fn toolbar(ui: &mut Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let document = app.pages().document();
    let shown = app.pages().shown().clone();
    let edit = editing(app);
    ui.horizontal_wrapped(|ui| {
        kit_ui::tabs(ui, kit, |ui| {
            for page in &document.pages {
                if kit_ui::tab(ui, kit, page.id == shown, &page.label).clicked() && page.id != shown {
                    acts.push(pages(PagesEvent::Show(page.id.clone())));
                }
            }
        });
        if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, ADD_PAGE).clicked() {
            acts.push(pages(PagesEvent::AddPage));
        }
        ui.menu_button(PAGE_MENU, |ui| {
            if kit_ui::row(ui, kit, false, RENAME).clicked() {
                acts.push(pages(PagesEvent::BeginRename(shown.clone())));
                ui.close();
            }
            for (shift, label) in [(Shift::Up, "Move page left"), (Shift::Down, "Move page right")] {
                if kit_ui::row(ui, kit, false, label).clicked() {
                    acts.push(pages(PagesEvent::MovePage(shown.clone(), shift)));
                }
            }
            if document.pages.len() > 1 && kit_ui::row(ui, kit, false, DELETE_PAGE).clicked() {
                acts.push(pages(PagesEvent::DeletePage(shown.clone())));
                ui.close();
            }
            ui.separator();
            ui.menu_button(RESET_PAGES, |ui| {
                ui.label(kit.text("Every page returns to its default widgets.", scene_style::TypeRole::Body, kit.c.overlay_quiet_ink));
                if kit_ui::button(ui, kit, Kind::Danger, Size::Small, "Reset all pages").clicked() {
                    acts.push(pages(PagesEvent::ResetPages));
                    ui.close();
                }
            });
        });
        let page = document.shown();
        let current = page.layout();
        ui.menu_button(format!("{LAYOUT_MENU}: {}", current.name), |ui| {
            for layout in &page.layouts {
                ui.horizontal(|ui| {
                    if kit_ui::row(ui, kit, layout.id == page.current, &layout.name).clicked() && layout.id != page.current {
                        acts.push(pages(PagesEvent::ChooseLayout(layout.id)));
                        ui.close();
                    }
                });
            }
            if page.layouts.len() > 1 {
                ui.separator();
                for layout in &page.layouts {
                    if kit_ui::row(ui, kit, false, &format!("Delete “{}”", layout.name)).clicked() {
                        acts.push(pages(PagesEvent::DeleteLayout(layout.id)));
                        ui.close();
                    }
                }
            }
            if edit.is_some() {
                ui.separator();
                if kit_ui::row(ui, kit, false, "Save layout…").clicked() {
                    acts.push(pages(PagesEvent::Done));
                    ui.close();
                }
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match edit {
            None => {
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, EDIT).clicked() {
                    acts.push(pages(PagesEvent::Edit));
                }
            }
            Some(_) => {
                if kit_ui::button(ui, kit, Kind::Primary, Size::Small, DONE).clicked() {
                    acts.push(pages(PagesEvent::Done));
                }
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, DISCARD).clicked() {
                    acts.push(pages(PagesEvent::Discard));
                }
                if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, RESET).clicked() {
                    acts.push(pages(PagesEvent::Reset));
                }
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, ADD_WIDGET).clicked() {
                    acts.push(pages(PagesEvent::Picker));
                }
            }
        });
    });
}

pub fn guides(ui: &Ui, kit: &Kit, grid: egui::Rect, columns: &[(f32, f32)]) {
    let painter = ui.painter_at(grid);
    for (x0, x1) in columns {
        let band = egui::Rect::from_x_y_ranges(grid.left() + x0..=grid.left() + x1, grid.y_range());
        painter.rect_filled(band, 0.0, kit.faded(kit.c.drop_band, kit.c.guide_opacity));
    }
}

fn bar<R>(ui: &mut Ui, kit: &Kit, rect: egui::Rect, salt: (&str, u32), layout: egui::Layout, add: impl FnOnce(&mut Ui) -> R) -> R {
    let c = &kit.c;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(salt).layout(layout), |ui| {
        kit_ui::overlay(ui, kit, kit.overlay().inner_margin(c.tab_track_pad as i8), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = c.tab_gap;
                add(ui)
            })
            .inner
        })
    })
    .inner
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub columns: u16,
    pub width: f32,
    pub metrics: app_state::layout::GridMetrics,
    pub origin: egui::Pos2,
}

impl Grid {
    fn at(&self, point: egui::Pos2) -> (u16, u16) {
        app_state::layout::cell_at((point.x - self.origin.x, point.y - self.origin.y), self.columns, self.width, self.metrics)
    }

    fn span(&self, size: Vec2) -> (u16, u16) {
        app_state::layout::span_at((size.x, size.y), self.columns, self.width, self.metrics)
    }

    fn rect(&self, cell: app_state::layout::Cell) -> egui::Rect {
        let r = app_state::layout::cell_rect(cell, self.columns, self.width, self.metrics);
        egui::Rect::from_min_size(self.origin + Vec2::new(r.x, r.y), Vec2::new(r.w, r.h))
    }
}

fn ghost(ui: &Ui, kit: &Kit, grid: &Grid, cell: app_state::layout::Cell) {
    let c = &kit.c;
    let rect = grid.rect(cell);
    let radius = kit.radius(scene_style::RadiusRole::Panel);
    ui.painter().rect_filled(rect, radius, kit.faded(c.drop_band, c.drop_opacity));
    ui.painter().rect_stroke(rect, radius, egui::Stroke::new(c.guide_stroke, kit.ink(c.guide_line)), egui::StrokeKind::Inside);
}

fn edit_spot(ui: &mut Ui, kit: &Kit, spot: &Spot, placement: &Placement, grid: Option<&Grid>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    ui.painter().rect_stroke(spot.rect, kit.radius(scene_style::RadiusRole::Panel), egui::Stroke::new(c.guide_stroke, kit.ink(c.guide_line)), egui::StrokeKind::Inside);
    let cell = placement.cell;
    let id = placement.id;
    let title = &spot.title;
    let inner = spot.rect.shrink(c.tab_track_pad);
    let height = c.icon_button_size + c.tab_track_pad + c.tab_track_pad + c.tab_track_pad + c.tab_track_pad;
    let top = egui::Rect::from_min_size(inner.min + Vec2::new(0.0, kit.bar), Vec2::new(inner.width(), height));
    let body = egui::Rect::from_min_max(egui::pos2(inner.left(), top.bottom()), inner.max);
    let dragged = ui.interact(body, Id::new(("body", id.0)), egui::Sense::click_and_drag());
    dragged.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{MOVE_OR_RESIZE} “{title}”")));
    bar(ui, kit, top, ("move", id.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
        let moves = [
            (Mark::Left, "left", cell.x > 0, (cell.x.saturating_sub(1), cell.y)),
            (Mark::Right, "right", cell.x + cell.w < app_state::layout::COLUMNS, (cell.x + 1, cell.y)),
            (Mark::Up, "up", cell.y > 0, (cell.x, cell.y.saturating_sub(1))),
            (Mark::Down, "down", true, (cell.x, cell.y + 1)),
        ];
        for (mark, way, enabled, (x, y)) in moves {
            if kit_ui::mark(ui, kit, mark, &format!("Move “{title}” {way}"), enabled).clicked() {
                acts.push(pages(PagesEvent::Move(id, x, y)));
            }
        }
        let response = kit_ui::button(ui, kit, Kind::Danger, Size::Small, REMOVE);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{REMOVE}: “{title}”")));
        if response.clicked() {
            acts.push(pages(PagesEvent::Remove(id)));
        }
    });
    let handle = egui::Rect::from_min_size(spot.rect.max - Vec2::splat(c.resize_handle_size), Vec2::splat(c.resize_handle_size));
    let corner = ui.interact(handle, Id::new(("corner", id.0)), egui::Sense::drag());
    corner.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{RESIZE} “{title}”")));
    ui.painter().add(egui::Shape::convex_polygon(vec![handle.right_top(), handle.right_bottom(), handle.left_bottom()], kit.ink(c.guide_line), egui::Stroke::NONE));
    if dragged.clicked() || dragged.drag_started() {
        dragged.request_focus();
    }
    if dragged.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(dragged.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        ui.painter().rect_stroke(spot.rect, kit.radius(scene_style::RadiusRole::Panel), egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Outside);
        let pressed: Vec<(egui::Key, bool)> = ui.input(|input| input.events.iter().filter_map(|event| match event {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, modifiers.shift)),
            _ => None,
        }).collect());
        let step = |at: u16, by: i32| u16::try_from(i32::from(at) + by).unwrap_or(at);
        let ways = [(egui::Key::ArrowLeft, (-1, 0)), (egui::Key::ArrowRight, (1, 0)), (egui::Key::ArrowUp, (0, -1)), (egui::Key::ArrowDown, (0, 1))];
        for (key, shift) in pressed {
            let Some(&(_, (dx, dy))) = ways.iter().find(|(way, _)| *way == key) else { continue };
            if shift {
                acts.push(pages(PagesEvent::Resize(id, step(cell.w, dx).max(1), step(cell.h, dy).max(1))));
            } else {
                acts.push(pages(PagesEvent::Move(id, step(cell.x, dx), step(cell.y, dy))));
            }
        }
    }
    let Some(grid) = grid else { return };
    let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let (pointer, origin) = ui.input(|input| (input.pointer.interact_pos(), input.pointer.press_origin()));
    let travel = pointer.zip(origin).map(|(pointer, origin)| pointer - origin);
    let released = ui.input(|input| input.pointer.any_released() || !input.pointer.any_down());
    for (response, resizing) in [(&dragged, false), (&corner, true)] {
        let cancelled = response.id.with(CANCELLED);
        if (response.dragged() || response.drag_stopped()) && escape {
            ui.data_mut(|data| data.insert_temp(cancelled, true));
        }
        if ui.data(|data| data.get_temp::<bool>(cancelled).unwrap_or(false)) {
            ui.ctx().stop_dragging();
            if released {
                ui.data_mut(|data| data.remove::<bool>(cancelled));
            }
            continue;
        }
        let kept = response.id.with(TRAVEL);
        if response.dragged()
            && let Some(travel) = travel
        {
            ui.data_mut(|data| data.insert_temp(kept, travel));
        }
        let Some(travel) = ui.data(|data| data.get_temp::<Vec2>(kept)).filter(|_| response.dragged() || response.drag_stopped()) else { continue };
        if response.drag_stopped() {
            ui.data_mut(|data| data.remove::<Vec2>(kept));
        }
        let target = if resizing {
            let (w, h) = grid.span(spot.rect.size() + travel);
            app_state::layout::Cell { w, h, ..cell }
        } else {
            let (x, y) = grid.at(spot.rect.min + travel);
            app_state::layout::Cell { x, y, ..cell }
        };
        ghost(ui, kit, grid, target);
        if response.drag_stopped() && released && target != cell {
            acts.push(pages(if resizing { PagesEvent::Resize(id, target.w, target.h) } else { PagesEvent::Move(id, target.x, target.y) }));
        }
    }
}

pub fn view_name(entry: &ViewEntry) -> String {
    match crate::catalogue::find(&entry.view).map(|view| view.label).filter(|label| !label.is_empty()) {
        Some(label) => format!("{} · {label}", entry.title),
        None => entry.title.clone(),
    }
}

pub fn overlays(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], grid: egui::Rect, cells: Option<&Grid>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    if let Some((draft, panel)) = editing(app) {
        egui::Area::new(Id::new("edit overlay")).order(Order::Middle).fixed_pos(grid.min).constrain(false).show(ctx, |ui| {
            ui.set_clip_rect(grid);
            ui.set_min_size(grid.size());
            for spot in spots {
                if let Some(placement) = draft.iter().find(|placement| placement.id == spot.placement) {
                    edit_spot(ui, kit, spot, placement, cells, acts);
                }
            }
        });
        match panel {
            Panel::Closed => {}
            Panel::Picker { query, chosen } => picker(ctx, kit, app, query, chosen.as_ref(), unavailable, acts),
            Panel::Naming { name } => naming(ctx, kit, app, name, acts),
            Panel::ConfirmDiscard => confirm(ctx, kit, "Discard your changes?", "The layout returns to how it was saved.", CONFIRM_DISCARD, acts),
            Panel::ConfirmReset => confirm(ctx, kit, "Reset this layout?", "The page returns to its default widgets. Nothing is saved until you choose Done.", CONFIRM_RESET, acts),
        }
    }
    match app.pages().task() {
        PageTask::Idle => {}
        PageTask::Renaming { label, .. } => {
            kit_ui::modal(ctx, kit, "rename page", |ui| {
                kit_ui::heading(ui, kit, "Rename page");
                let mut text = label.clone();
                let response = kit_ui::field(ui, kit, &mut text, NAME, Id::new("page name"));
                if !response.has_focus() && !response.lost_focus() && ui.memory(|memory| memory.focused().is_none()) {
                    response.request_focus();
                }
                if response.changed() {
                    acts.push(pages(PagesEvent::Name(text)));
                }
                let entered = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, SAVE).clicked() || entered {
                        acts.push(pages(PagesEvent::Confirm));
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CANCEL).clicked() {
                        acts.push(pages(PagesEvent::Back));
                    }
                });
            });
        }
        PageTask::Deleting { page } => {
            let label = app.pages().document().page(page).map(|page| page.label.clone()).unwrap_or_default();
            confirm(ctx, kit, &format!("Delete “{label}”?"), "Its widgets and layouts are removed.", CONFIRM_DELETE, acts);
        }
    }
    match app.frames() {
        Frames::Resting { .. } => {}
        Frames::Open { placement, popover, .. } => {
            if let (Some(spot), Some(chosen)) = (spots.iter().find(|spot| spot.placement == *placement), app.pages().placement(*placement)) {
                popover_area(ctx, kit, app, spot, chosen, *popover, acts);
            }
        }
        Frames::Undoable { placement, left, .. } => {
            let title = spots.iter().find(|spot| spot.placement == *placement).map(|spot| spot.title.clone()).unwrap_or_default();
            let at = egui::pos2(grid.center().x, grid.bottom() - kit.c.button_height - kit.space(scene_style::SpaceRole::Xl));
            egui::Area::new(Id::new("undo toast")).order(Order::Foreground).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).show(ctx, |ui| {
                kit_ui::overlay(ui, kit, kit.overlay(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(kit.text(format!("“{title}” was reset."), scene_style::TypeRole::Body, kit.c.overlay_ink));
                        let seconds = left.ceil().max(0.0) as u32;
                        let undo = kit_ui::button(ui, kit, Kind::Primary, Size::Small, &format!("{UNDO} ({seconds})"));
                        undo.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, UNDO));
                        if undo.clicked() {
                            acts.push(frames(FramesEvent::Undo));
                        }
                    });
                });
            });
        }
    }
}

fn confirm(ctx: &egui::Context, kit: &Kit, title: &str, detail: &str, act: &str, acts: &mut Vec<Act>) {
    kit_ui::modal(ctx, kit, title, |ui| {
        kit_ui::heading(ui, kit, title);
        ui.label(kit.text(detail, scene_style::TypeRole::Body, kit.c.overlay_quiet_ink));
        ui.horizontal(|ui| {
            if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, act).clicked() {
                acts.push(pages(PagesEvent::Confirm));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CANCEL).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
        });
    });
}

fn naming(ctx: &egui::Context, kit: &Kit, app: &App, name: &str, acts: &mut Vec<Act>) {
    let current = app.pages().document().shown().layout().name.clone();
    kit_ui::modal(ctx, kit, "save layout", |ui| {
        kit_ui::heading(ui, kit, "Save layout");
        let mut text = name.to_owned();
        let response = kit_ui::field(ui, kit, &mut text, NAME, Id::new("layout name"));
        if response.changed() {
            acts.push(pages(PagesEvent::Name(text)));
        }
        ui.horizontal_wrapped(|ui| {
            if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, SAVE_NEW).clicked() {
                acts.push(pages(PagesEvent::Save(SaveAs::New)));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, &format!("Update “{current}”")).clicked() {
                acts.push(pages(PagesEvent::Save(SaveAs::Update)));
            }
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CONFIRM_DISCARD).clicked() {
                acts.push(pages(PagesEvent::Discard));
            }
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CANCEL).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
        });
    });
}

pub fn matches(entry: &ViewEntry, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || view_name(entry).to_lowercase().contains(&query) || entry.category.to_lowercase().contains(&query)
}

fn picker(ctx: &egui::Context, kit: &Kit, app: &App, query: &str, chosen: Option<&ViewRef>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    kit_ui::modal(ctx, kit, "picker", |ui| {
        ui.set_width(c.picker_width.min(ui.ctx().content_rect().width() - c.modal_pad_x - c.modal_pad_x));
        kit_ui::heading(ui, kit, ADD_WIDGET);
        let mut text = query.to_owned();
        let response = kit_ui::field(ui, kit, &mut text, FIND_VIEW, Id::new("picker query"));
        if response.changed() {
            acts.push(pages(PagesEvent::Query(text)));
        }
        let catalogue = app.pages().catalogue();
        let mut groups: BTreeMap<&str, Vec<&ViewEntry>> = BTreeMap::new();
        for entry in catalogue.views.iter().filter(|entry| matches(entry, query)) {
            groups.entry(entry.category.as_str()).or_default().push(entry);
        }
        egui::ScrollArea::vertical().max_height(c.picker_height).show(ui, |ui| {
            if groups.is_empty() {
                ui.label(kit.text("No widget matches.", scene_style::TypeRole::Body, c.overlay_quiet_ink));
            }
            for (group, entries) in groups {
                kit_ui::group(ui, kit, group);
                for entry in entries {
                    let why = unavailable.get(&entry.view);
                    ui.add_enabled_ui(why.is_none(), |ui| {
                        let label = match why {
                            Some(_) => format!("{} · {NOT_AVAILABLE}", view_name(entry)),
                            None => view_name(entry),
                        };
                        let response = kit_ui::row(ui, kit, chosen == Some(&entry.view), &label);
                        let response = match why {
                            Some(why) => response.on_disabled_hover_text(why),
                            None => response,
                        };
                        if response.clicked() {
                            acts.push(pages(PagesEvent::Pick(entry.view.clone())));
                        }
                        if response.double_clicked() || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))) {
                            acts.push(pages(PagesEvent::Add(entry.view.clone())));
                        }
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            let can = chosen.is_some_and(|view| !unavailable.contains_key(view));
            if ui.add_enabled_ui(can, |ui| kit_ui::button(ui, kit, Kind::Primary, Size::Regular, ADD)).inner.clicked()
                && let Some(view) = chosen
            {
                acts.push(pages(PagesEvent::Add(view.clone())));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CLOSE_PICKER).clicked() {
                acts.push(pages(PagesEvent::Back));
            }
        });
    });
}

pub fn popover_name(popover: Popover) -> &'static str {
    match popover {
        Popover::Settings => "Widget settings",
        Popover::Countries => "Countries",
        Popover::Time => "Time",
        Popover::View => "View",
    }
}

fn popover_area(ctx: &egui::Context, kit: &Kit, app: &App, spot: &Spot, placement: &Placement, popover: Popover, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let at = egui::pos2(spot.rect.right() - c.popover_width, spot.rect.top() + kit.bar);
    let id = placement.id;
    let response = egui::Area::new(Id::new("popover")).order(Order::Foreground).fixed_pos(at).constrain(true).show(ctx, |ui| {
        kit_ui::overlay(ui, kit, kit.overlay(), |ui| {
            ui.set_width(c.popover_width);
            kit_ui::heading(ui, kit, &format!("{} · {}", spot.title, popover_name(popover)));
            kit_ui::tabs(ui, kit, |ui| {
                for each in [Popover::Settings, Popover::View, Popover::Countries, Popover::Time] {
                    if kit_ui::tab(ui, kit, each == popover, popover_name(each)).clicked() && each != popover {
                        acts.push(frames(FramesEvent::Open(id, each)));
                    }
                }
            });
            let Some(entry) = app.pages().catalogue().view(&placement.view) else {
                ui.label(kit.text(app_state::layout::not_installed(&placement.view.kind), scene_style::TypeRole::Body, c.overlay_quiet_ink));
                return;
            };
            let set = |change: Change| frames(FramesEvent::Set(id, change));
            match popover {
                Popover::Settings => settings(ui, kit, app, placement, entry, acts, &set),
                Popover::View => {
                    for other in app.pages().catalogue().views.iter().filter(|other| other.category == entry.category) {
                        if kit_ui::row(ui, kit, other.view == placement.view, &view_name(other)).clicked() && other.view != placement.view {
                            acts.push(set(Change::View(other.view.clone())));
                        }
                    }
                }
                Popover::Countries => countries(ui, kit, placement, acts, &set),
                Popover::Time => time(ui, kit, app, placement, entry, acts, &set),
            }
            ui.separator();
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CLOSE).clicked() {
                acts.push(frames(FramesEvent::Close));
            }
        });
    });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) || response.response.clicked_elsewhere() && ctx.input(|input| input.pointer.any_pressed()) && !response.response.rect.contains(ctx.input(|input| input.pointer.interact_pos().unwrap_or_default())) {
        acts.push(frames(FramesEvent::Close));
    }
}

fn settings(ui: &mut Ui, kit: &Kit, app: &App, placement: &Placement, entry: &ViewEntry, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = &kit.c;
    let id = placement.id;
    kit_ui::group(ui, kit, TITLE);
    let field_id = Id::new(("title", id.0));
    let mut title = drafted(ui, field_id, placement.title.clone().unwrap_or_default());
    let field = kit_ui::field(ui, kit, &mut title, TITLE, field_id);
    keep(ui, field_id, &title);
    let given = (!title.trim().is_empty()).then(|| title.trim().to_owned());
    if field.lost_focus() && given != placement.title {
        acts.push(set(Change::Title(given)));
    }
    for option in &entry.options {
        if let Some(value) = option_control(ui, kit, option, placement.options.get(&option.name)) {
            acts.push(set(Change::Option(option.name.clone(), value)));
        }
    }
    kit_ui::group(ui, kit, ZOOM);
    let mut zoom = f32::from(placement.zoom);
    let range = app_state::layout::ZOOMS;
    let slider = ui.add(egui::Slider::new(&mut zoom, f32::from(*range.start())..=f32::from(*range.end())).integer());
    slider.widget_info(|| egui::WidgetInfo::slider(true, f64::from(zoom), ZOOM));
    if slider.changed() && zoom.round() as u16 != placement.zoom {
        acts.push(set(Change::Zoom(zoom.round() as u16)));
    }
    ui.add_space(c.tooltip_row_gap);
    ui.horizontal_wrapped(|ui| {
        ui.menu_button(ADD_BELOW, |ui| {
            for other in &app.pages().catalogue().views {
                if kit_ui::row(ui, kit, false, &view_name(other)).clicked() {
                    acts.push(pages(PagesEvent::AddBelow { source: id, view: other.view.clone() }));
                    ui.close();
                }
            }
        });
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, RESET_WIDGET).clicked() {
            acts.push(Act::App(AppEvent::ResetWidget(id)));
        }
        if editing(app).is_some() && kit_ui::button(ui, kit, Kind::Danger, Size::Small, REMOVE).clicked() {
            acts.push(pages(PagesEvent::Remove(id)));
            acts.push(frames(FramesEvent::Close));
        }
    });
}

pub fn option_control(ui: &mut Ui, kit: &Kit, option: &OptionEntry, value: Option<&OptionValue>) -> Option<OptionValue> {
    kit_ui::group(ui, kit, &option.label);
    match &option.kind {
        OptionKind::Choice { choices, default } => choice_option(ui, kit, choices, default, value),
        OptionKind::Toggle { default } => toggle_option(ui, &option.label, *default, value),
        OptionKind::Count { min, max, default } => count_option(ui, &option.label, *min, *max, *default, value),
        OptionKind::Country => country_option(ui, kit, option, value),
        OptionKind::Countries => countries_option(ui, kit, option, value),
    }
}

fn choice_option(ui: &mut Ui, kit: &Kit, choices: &[String], default: &str, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Choice(choice)) => choice.as_str(),
        _ => default,
    };
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        for choice in choices {
            if kit_ui::tab(ui, kit, choice == current, choice).clicked() && choice != current {
                out = Some(OptionValue::Choice(choice.clone()));
            }
        }
    });
    out
}

fn toggle_option(ui: &mut Ui, label: &str, default: bool, value: Option<&OptionValue>) -> Option<OptionValue> {
    let mut on = match value {
        Some(OptionValue::Toggle(on)) => *on,
        _ => default,
    };
    ui.checkbox(&mut on, label).changed().then_some(OptionValue::Toggle(on))
}

fn count_option(ui: &mut Ui, label: &str, min: u32, max: u32, default: Option<u32>, value: Option<&OptionValue>) -> Option<OptionValue> {
    let current = match value {
        Some(OptionValue::Count(count)) => *count,
        _ => default,
    };
    let mut shown = current.unwrap_or(min) as f64;
    let response = ui.add(egui::Slider::new(&mut shown, f64::from(min)..=f64::from(max)).integer());
    response.widget_info(|| egui::WidgetInfo::slider(true, shown, label));
    let changed = response.changed();
    let next = Some(shown.round() as u32);
    (changed && next != current).then_some(OptionValue::Count(next))
}

fn drafted(ui: &Ui, id: Id, saved: String) -> String {
    if ui.memory(|memory| memory.has_focus(id)) {
        ui.data(|data| data.get_temp::<String>(id)).unwrap_or(saved)
    } else {
        saved
    }
}

fn keep(ui: &Ui, id: Id, text: &str) {
    ui.data_mut(|data| data.insert_temp(id, text.to_owned()));
}

fn tags_field(ui: &mut Ui, kit: &Kit, option: &OptionEntry, given: String) -> Option<Vec<String>> {
    let id = Id::new(("option", option.name.as_str()));
    let mut text = drafted(ui, id, given.clone());
    let response = kit_ui::field(ui, kit, &mut text, &option.label, id);
    keep(ui, id, &text);
    (response.lost_focus() && text != given).then(|| text.split([',', ' ']).map(str::trim).filter(|tag| !tag.is_empty()).map(str::to_uppercase).collect())
}

fn country_option(ui: &mut Ui, kit: &Kit, option: &OptionEntry, value: Option<&OptionValue>) -> Option<OptionValue> {
    let given = match value {
        Some(OptionValue::Country(Some(tag))) => tag.clone(),
        _ => String::new(),
    };
    tags_field(ui, kit, option, given).map(|tags| OptionValue::Country(tags.into_iter().next()))
}

fn countries_option(ui: &mut Ui, kit: &Kit, option: &OptionEntry, value: Option<&OptionValue>) -> Option<OptionValue> {
    let given = match value {
        Some(OptionValue::Countries(tags)) => tags.join(", "),
        _ => String::new(),
    };
    tags_field(ui, kit, option, given).map(OptionValue::Countries)
}

fn countries(ui: &mut Ui, kit: &Kit, placement: &Placement, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let current = &placement.countries;
    let choices = [("Follow the map", Countries::Follow), ("All countries", Countries::All), ("Players", Countries::Group(Group::Humans))];
    for (label, countries) in choices {
        if kit_ui::row(ui, kit, *current == countries, label).clicked() && *current != countries {
            acts.push(set(Change::Countries(countries)));
        }
    }
    let given = match current {
        Countries::Tags(tags) => tags.join(", "),
        _ => String::new(),
    };
    let option = OptionEntry { name: "countries".into(), label: "Chosen countries (tags)".into(), kind: OptionKind::Countries, single_country: false };
    kit_ui::group(ui, kit, &option.label);
    if let Some(tags) = tags_field(ui, kit, &option, given) {
        acts.push(set(Change::Countries(Countries::Tags(tags))));
    }
}

fn time(ui: &mut Ui, kit: &Kit, app: &App, placement: &Placement, entry: &ViewEntry, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let hour = app.sample().map(|sample| sample.hour());
    for kind in &entry.times {
        let (label, mode) = match kind {
            TimeKind::Follow => ("Follow playback", Some(TimeMode::Follow)),
            TimeKind::Campaign => ("Whole campaign", Some(TimeMode::Campaign)),
            TimeKind::Pin => ("Pin to the shown hour", hour.map(TimeMode::Pin)),
            TimeKind::Range => continue,
        };
        let on = placement.time.kind() == *kind;
        if let Some(mode) = mode
            && kit_ui::row(ui, kit, on, label).clicked()
            && placement.time != mode
        {
            acts.push(set(Change::Time(mode)));
        }
    }
}
