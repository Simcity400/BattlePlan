use std::collections::BTreeMap;

use app_state::app::{App, AppEvent};
use app_state::frame::{Frames, FramesEvent, Popover};
use app_state::layout::{Change, OptionEntry, OptionKind, OptionValue, Placement, PlacementId, TimeKind, TimeMode, ViewEntry, ViewRef};
use app_state::pages::{Edit, PageTask, PagesEvent, Panel, SaveAs, Shift};
use egui::{Id, Order, Ui, Vec2};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};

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
pub const REMOVE_SHORT: &str = "Remove";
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
pub const FOLLOW_HEADER: &str = "Follow header country";
pub const CLEAR_COUNTRY: &str = "Clear";
pub const CLEAR_COUNTRIES: &str = "Clear selection";
pub const CHANGE_COUNTRY: &str = "Change country…";
pub const CHANGE_COUNTRIES: &str = "Change countries…";
pub const CHOICES: &str = "Choices";
pub const NOT_READ_YET: &str = "The choices come with this widget’s reading of the hour; it has not been read yet.";
pub const NOTHING_TO_CHOOSE: &str = "Nothing to choose at this hour.";
const CANCELLED: &str = "drag cancelled";
const TRAVEL: &str = "drag travel";

pub struct CountryChooser<'a> {
    pub list: &'a [crate::header::Country],
    pub flags: &'a BTreeMap<std::sync::Arc<str>, egui::TextureId>,
    pub rows: Option<&'a RowChoices>,
}

pub type Listed = Result<std::sync::Arc<[views::choices::Listed]>, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct RowChoices {
    pub placement: PlacementId,
    pub options: BTreeMap<String, Listed>,
}

impl CountryChooser<'_> {
    fn listed(&self, placement: PlacementId, option: &str) -> Option<&Listed> {
        self.rows.filter(|rows| rows.placement == placement).and_then(|rows| rows.options.get(option))
    }
}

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
    Act::app(AppEvent::Pages(event))
}

fn frames(event: FramesEvent) -> Act {
    Act::app(AppEvent::Frames(event))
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
    let header = egui::Rect::from_min_max(inner.min, egui::pos2(inner.right() - c.icon_button_size, spot.rect.top() + kit.bar));
    let body = egui::Rect::from_min_max(egui::pos2(inner.left(), header.bottom()), inner.max);
    let dragged = ui.interact(body, Id::new(("body", id.0)), egui::Sense::click_and_drag());
    dragged.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{MOVE_OR_RESIZE} “{title}”")));
    ui.scope_builder(egui::UiBuilder::new().max_rect(header).id_salt(("remove", id.0)).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        let response = kit_ui::button(ui, kit, Kind::Danger, Size::Small, REMOVE_SHORT);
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
    if dragged.has_focus() && !ui.memory(|memory| memory.had_focus_last_frame(dragged.id)) {
        ui.ctx().request_repaint();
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
    let release = ui.input(|input| input.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { pos, pressed: false, .. } => Some(*pos),
        _ => None,
    }));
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
            && let Some(origin) = origin
        {
            ui.data_mut(|data| data.insert_temp(kept, origin));
        }
        let Some(start) = ui.data(|data| data.get_temp::<egui::Pos2>(kept)).filter(|_| response.dragged() || response.drag_stopped()) else { continue };
        if response.drag_stopped() {
            ui.data_mut(|data| data.remove::<egui::Pos2>(kept));
        }
        let at = if response.drag_stopped() { release.or(pointer) } else { pointer };
        let Some(travel) = at.map(|at| at - start) else { continue };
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

pub fn own_views(kind: &str) -> Vec<(ViewRef, String)> {
    crate::catalogue::kin(kind).into_iter().map(|view| (crate::catalogue::view_ref(view), crate::catalogue::view_label(view).to_owned())).collect()
}

pub fn view_name(entry: &ViewEntry) -> String {
    match crate::catalogue::find(&entry.view).map(|view| view.label).filter(|label| !label.is_empty()) {
        Some(label) => format!("{} · {label}", entry.title),
        None => entry.title.clone(),
    }
}

#[expect(clippy::too_many_arguments, reason = "overlay pass gathers each frame-owned overlay input without allocating a wrapper")]
pub fn overlays(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], grid: egui::Rect, cells: Option<&Grid>, unavailable: &BTreeMap<ViewRef, String>, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>) {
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
                popover_area(ctx, kit, app, spot, chosen, *popover, chooser, acts);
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

pub fn picker_groups<'a>(catalogue: &'a app_state::layout::Catalogue, query: &str) -> Vec<(&'a str, Vec<&'a ViewEntry>)> {
    let mut groups: Vec<(&str, Vec<&ViewEntry>)> = Vec::new();
    for entry in catalogue.views.iter().filter(|entry| matches(entry, query)) {
        match groups.iter_mut().find(|(group, _)| *group == entry.category) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((entry.category.as_str(), vec![entry])),
        }
    }
    groups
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
        let groups = picker_groups(app.pages().catalogue(), query);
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

#[expect(clippy::too_many_arguments, reason = "popover renders one placement with its shared country chooser")]
fn popover_area(ctx: &egui::Context, kit: &Kit, app: &App, spot: &Spot, placement: &Placement, popover: Popover, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let at = egui::pos2(spot.rect.right() - c.popover_width, spot.rect.top() + kit.bar);
    let id = placement.id;
    let response = egui::Area::new(Id::new("popover")).order(Order::Foreground).fixed_pos(at).constrain(true).show(ctx, |ui| {
        kit_ui::overlay(ui, kit, kit.overlay(), |ui| {
            ui.set_width(c.popover_width);
            let shown = app.pages().catalogue().view(&placement.view);
            let rows = shown.is_some_and(|entry| entry.options.iter().any(|option| matches!(option.kind, OptionKind::Row { .. } | OptionKind::Rows { .. })));
            let name = |each: Popover| if each == Popover::Countries && rows { CHOICES } else { popover_name(each) };
            kit_ui::heading(ui, kit, &format!("{} · {}", spot.title, name(popover)));
            kit_ui::tabs(ui, kit, |ui| {
                let has_countries = shown.is_some_and(|entry| country_options(entry).next().is_some());
                let has_views = crate::catalogue::kin(&placement.view.kind).len() > 1;
                for each in [Popover::Settings, Popover::View, Popover::Countries, Popover::Time].into_iter().filter(|each| (*each != Popover::Countries || has_countries) && (*each != Popover::View || has_views)) {
                    if kit_ui::tab(ui, kit, each == popover, name(each)).clicked() && each != popover {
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
                Popover::Settings => settings(ui, kit, app, placement, entry, chooser, acts, &set),
                Popover::View => {
                    for (other, label) in own_views(&placement.view.kind) {
                        if kit_ui::row(ui, kit, other == placement.view, &label).clicked() && other != placement.view {
                            acts.push(set(Change::View(other)));
                        }
                    }
                }
                Popover::Countries => countries(ui, kit, placement, entry, chooser, acts, &set),
                Popover::Time => time(ui, kit, app, placement, entry, acts, &set),
            }
            ui.separator();
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CLOSE).clicked() {
                acts.push(frames(FramesEvent::Close));
            }
        });
    });
    if popover != Popover::Settings && ctx.input(|input| input.key_pressed(egui::Key::F10) && input.modifiers.shift) {
        acts.push(frames(FramesEvent::Open(id, Popover::Settings)));
    } else if ctx.input(|input| input.key_pressed(egui::Key::Escape))
        || response.response.clicked_elsewhere() && ctx.input(|input| input.pointer.any_pressed()) && !response.response.rect.contains(ctx.input(|input| input.pointer.interact_pos().unwrap_or_default()))
    {
        acts.push(frames(FramesEvent::Close));
    }
}

#[expect(clippy::too_many_arguments, reason = "settings section summarises country choices and writes placement changes")]
fn settings(ui: &mut Ui, kit: &Kit, app: &App, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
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
        match option.kind {
            OptionKind::Country | OptionKind::Countries => {
                kit_ui::group(ui, kit, &option.label);
                let label_of = |tag: &str| chooser.list.iter().find(|country| country.tag == tag).map(crate::header::Country::label).unwrap_or_else(|| tag.to_owned());
                let summary = match placement.options.get(&option.name) {
                    Some(OptionValue::Country(Some(tag))) => label_of(tag),
                    Some(OptionValue::Countries(tags)) if !tags.is_empty() => tags.iter().map(|tag| label_of(tag)).collect::<Vec<_>>().join(", "),
                    _ if option.kind == OptionKind::Country && option.name == app_state::layout::COUNTRY_OPTION => FOLLOW_HEADER.to_owned(),
                    _ => "None".to_owned(),
                };
                let action = if option.kind == OptionKind::Country { CHANGE_COUNTRY } else { CHANGE_COUNTRIES };
                ui.horizontal_wrapped(|ui| {
                    ui.label(kit.text(summary, scene_style::TypeRole::Body, c.overlay_quiet_ink));
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, action).clicked() {
                        acts.push(frames(FramesEvent::Open(id, Popover::Countries)));
                    }
                });
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => {
                kit_ui::group(ui, kit, &option.label);
                let listed = chooser.listed(id, &option.name).and_then(|listed| listed.as_ref().ok());
                let label_of = |key: &str| listed.and_then(|rows| rows.iter().find(|row| row.key == key)).map_or_else(|| key.to_owned(), |row| row.label.clone());
                let summary = match placement.options.get(&option.name) {
                    Some(OptionValue::Row(Some(key))) => label_of(key),
                    Some(OptionValue::Rows(keys)) if !keys.is_empty() => keys.iter().map(|key| label_of(key)).collect::<Vec<_>>().join(", "),
                    _ => unset_summary(unset, &option.label),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(kit.text(summary, scene_style::TypeRole::Body, c.overlay_quiet_ink));
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, &format!("Change {}…", option.label.to_lowercase())).clicked() {
                        acts.push(frames(FramesEvent::Open(id, Popover::Countries)));
                    }
                });
            }
            _ => {
                if let Some(value) = option_control(ui, kit, option, placement.options.get(&option.name)) {
                    acts.push(set(Change::Option(option.name.clone(), value)));
                }
            }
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
            acts.push(Act::app(AppEvent::ResetWidget(id)));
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
        OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. } => None,
    }
}

fn unset_summary(unset: app_state::layout::Unset, label: &str) -> String {
    match unset {
        app_state::layout::Unset::Follow => format!("{FOLLOW_HEADER}’s {}", label.to_lowercase()),
        app_state::layout::Unset::Choose => "None".to_owned(),
        app_state::layout::Unset::Every => "All".to_owned(),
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

pub fn drafted(ui: &Ui, id: Id, saved: String) -> String {
    if ui.memory(|memory| memory.has_focus(id)) {
        ui.data(|data| data.get_temp::<String>(id)).unwrap_or(saved)
    } else {
        saved
    }
}

pub fn keep(ui: &Ui, id: Id, text: &str) {
    ui.data_mut(|data| data.insert_temp(id, text.to_owned()));
}

pub const NO_COUNTRY_CHOICE: &str = "This view has no country choice.";

fn country_options(entry: &ViewEntry) -> impl Iterator<Item = &OptionEntry> {
    entry.options.iter().filter(|option| matches!(option.kind, OptionKind::Country | OptionKind::Countries | OptionKind::Row { .. } | OptionKind::Rows { .. }))
}

struct Item<'a> {
    key: &'a str,
    label: std::borrow::Cow<'a, str>,
    art: Option<&'a std::sync::Arc<str>>,
}

enum Picked {
    Unset,
    Key(String),
}

struct Chooser<'a> {
    salt: (u32, &'a str),
    find: &'a str,
    items: Vec<Item<'a>>,
    rows: Result<(), String>,
    chosen: Vec<&'a str>,
    multi: bool,
    unset: &'a str,
    gone: &'a dyn Fn(&str) -> String,
    unknown: &'a dyn Fn(&str) -> String,
    nothing: &'a str,
}

fn country_row(ui: &mut Ui, kit: &Kit, item: &Item<'_>, flags: &BTreeMap<std::sync::Arc<str>, egui::TextureId>, selected: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        if let Some(texture) = item.art.and_then(|art| flags.get(art)) {
            ui.add(egui::Image::new((*texture, Vec2::new(kit.c.tooltip_row_flag_width, kit.c.tooltip_row_flag_height))));
        }
        clicked = kit_ui::row(ui, kit, selected, &item.label).clicked();
    });
    clicked
}

fn choose(ui: &mut Ui, kit: &Kit, chooser: Chooser<'_>, flags: &BTreeMap<std::sync::Arc<str>, egui::TextureId>) -> Option<Picked> {
    let c = &kit.c;
    let quiet = |ui: &mut Ui, text: String| {
        ui.label(kit.text(text, scene_style::TypeRole::Body, c.overlay_quiet_ink));
    };
    let search_id = Id::new(("country search", chooser.salt.0, chooser.salt.1));
    let mut query = drafted(ui, search_id, String::new());
    kit_ui::field(ui, kit, &mut query, chooser.find, search_id);
    keep(ui, search_id, &query);
    let needle = query.trim().to_lowercase();
    let mut picked = None;
    if (!chooser.multi || !chooser.chosen.is_empty()) && kit_ui::row(ui, kit, !chooser.multi && chooser.chosen.is_empty(), chooser.unset).clicked() && !chooser.chosen.is_empty() {
        picked = Some(Picked::Unset);
    }
    if let Err(why) = chooser.rows {
        quiet(ui, why);
        return picked;
    }
    if !chooser.items.is_empty() {
        for key in chooser.chosen.iter().filter(|key| !chooser.items.iter().any(|item| item.key == **key)) {
            quiet(ui, (chooser.gone)(*key));
        }
    }
    let filtered: Vec<&Item<'_>> = chooser.items.iter().filter(|item| needle.is_empty() || item.label.to_lowercase().contains(&needle) || item.key.to_lowercase().contains(&needle)).collect();
    if filtered.is_empty() {
        quiet(ui, if query.trim().is_empty() { chooser.nothing.to_owned() } else { (chooser.unknown)(query.trim()) });
        return picked;
    }
    egui::ScrollArea::vertical().id_salt(("countries", chooser.salt.0, chooser.salt.1)).max_height(c.picker_height).show_rows(ui, c.row_height, filtered.len(), |ui, range| {
        for item in &filtered[range] {
            if country_row(ui, kit, item, flags, chooser.chosen.contains(&item.key)) {
                picked = Some(Picked::Key(item.key.to_owned()));
            }
        }
    });
    picked
}

fn named(row: &views::choices::Listed) -> std::borrow::Cow<'_, str> {
    match &row.group {
        Some(group) => std::borrow::Cow::Owned(format!("{} · {group}", row.label)),
        None => std::borrow::Cow::Borrowed(row.label.as_str()),
    }
}

fn value(picked: Picked, multi: bool, chosen: &[&str], one: fn(Option<String>) -> OptionValue, many: fn(Vec<String>) -> OptionValue) -> OptionValue {
    match (picked, multi) {
        (Picked::Unset, false) => one(None),
        (Picked::Unset, true) => many(Vec::new()),
        (Picked::Key(key), false) => one(Some(key)),
        (Picked::Key(key), true) => {
            let mut next: Vec<String> = chosen.iter().map(|chosen| (*chosen).to_owned()).collect();
            match next.iter().position(|chosen| *chosen == key) {
                Some(at) => {
                    next.remove(at);
                }
                None => next.push(key),
            }
            many(next)
        }
    }
}

fn countries(ui: &mut Ui, kit: &Kit, placement: &Placement, entry: &ViewEntry, chooser: &CountryChooser<'_>, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let c = &kit.c;
    let mut offered = false;
    let country_gone = |tag: &str| format!("{tag} isn’t in this recording at this date.");
    for option in country_options(entry) {
        offered = true;
        kit_ui::group(ui, kit, &option.label);
        let salt = (placement.id.0, option.name.as_str());
        let saved = placement.options.get(&option.name);
        let picked = match option.kind {
            OptionKind::Country | OptionKind::Countries => {
                let multi = option.kind == OptionKind::Countries;
                let chosen: Vec<&str> = match saved {
                    Some(OptionValue::Country(Some(tag))) => vec![tag.as_str()],
                    Some(OptionValue::Countries(tags)) => tags.iter().map(String::as_str).collect(),
                    _ => Vec::new(),
                };
                let unset = match (multi, option.name == app_state::layout::COUNTRY_OPTION) {
                    (true, _) => CLEAR_COUNTRIES,
                    (false, true) => FOLLOW_HEADER,
                    (false, false) => CLEAR_COUNTRY,
                };
                let items = chooser.list.iter().map(|country| Item { key: &country.tag, label: country.label().into(), art: country.art.as_ref() }).collect();
                let asked = Chooser { salt, find: crate::header::FIND_COUNTRY, items, rows: Ok(()), chosen: chosen.clone(), multi, unset, gone: &country_gone, unknown: &country_gone, nothing: "No countries at this date." };
                choose(ui, kit, asked, chooser.flags).map(|picked| value(picked, multi, &chosen, OptionValue::Country, OptionValue::Countries))
            }
            OptionKind::Row { unset } | OptionKind::Rows { unset } => {
                let Some((spec, choices)) = crate::catalogue::choices(&placement.view, &option.name) else { continue };
                let multi = matches!(option.kind, OptionKind::Rows { .. });
                let chosen: Vec<&str> = match saved {
                    Some(OptionValue::Row(Some(key))) => vec![key.as_str()],
                    Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
                    _ => Vec::new(),
                };
                let follow = unset_summary(app_state::layout::Unset::Follow, &option.label);
                let unset = match (multi, unset) {
                    (true, _) => CLEAR_COUNTRIES,
                    (false, app_state::layout::Unset::Follow) => follow.as_str(),
                    (false, _) => CLEAR_COUNTRY,
                };
                let (items, rows) = match chooser.listed(placement.id, &option.name) {
                    Some(Ok(listed)) => (listed.iter().map(|row| Item { key: &row.key, label: named(row), art: row.art.as_ref().map(|art| &art.handle) }).collect(), Ok(())),
                    Some(Err(why)) => (Vec::new(), Err(why.clone())),
                    None => (Vec::new(), Err(NOT_READ_YET.to_owned())),
                };
                let gone = |key: &str| format!("{}.", views::choices::absent(spec, &[key]));
                let unknown = |query: &str| format!("{query} isn’t among the choices at this hour.");
                let asked = Chooser { salt, find: choices.find, items, rows, chosen: chosen.clone(), multi, unset, gone: &gone, unknown: &unknown, nothing: NOTHING_TO_CHOOSE };
                choose(ui, kit, asked, chooser.flags).map(|picked| value(picked, multi, &chosen, OptionValue::Row, OptionValue::Rows))
            }
            _ => None,
        };
        if let Some(value) = picked {
            acts.push(set(Change::Option(option.name.clone(), value)));
        }
    }
    if !offered {
        ui.label(kit.text(NO_COUNTRY_CHOICE, scene_style::TypeRole::Body, c.overlay_quiet_ink));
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
