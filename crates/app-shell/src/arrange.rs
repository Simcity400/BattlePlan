use std::collections::BTreeMap;

use app_state::app::{App, AppEvent};
use app_state::layout::{Placement, PlacementId, ViewEntry, ViewRef};
use app_state::pages::{Edit, PagesEvent, Panel};
use egui::{Id, Order, Ui, Vec2};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};

pub use crate::popovers::{NO_COUNTRY_CHOICE, drafted, keep, matches, option_control, picker_groups, popover_name};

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
    pub(crate) fn listed(&self, placement: PlacementId, option: &str) -> Option<&Listed> {
        self.rows.filter(|rows| rows.placement == placement).and_then(|rows| rows.options.get(option))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpotControls {
    pub menu: Option<egui::Rect>,
    pub country: Option<egui::Rect>,
    pub time: Option<egui::Rect>,
    pub view_menu: Option<egui::Rect>,
    pub icon: Option<egui::Rect>,
    pub country_label: Option<String>,
    pub time_label: Option<String>,
    pub view_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub placement: PlacementId,
    pub title: String,
    pub rect: egui::Rect,
    pub controls: SpotControls,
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
        crate::popovers::page_menu(ui, kit, app, acts);
        crate::popovers::layout_menu(ui, kit, app, acts);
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
pub fn overlays(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], grid: egui::Rect, cells: Option<&Grid>, unavailable: &BTreeMap<ViewRef, String>, chooser: &CountryChooser<'_>, icon_menu: Option<&crate::popovers::IconMenu>, pointer: Option<egui::Pos2>, acts: &mut Vec<Act>) {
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
        crate::popovers::panel_overlays(ctx, kit, app, panel, unavailable, acts);
    }
    crate::popovers::page_task_overlay(ctx, kit, app, acts);
    crate::popovers::frame_overlay(ctx, kit, app, spots, grid, chooser, icon_menu, pointer, acts);
}
