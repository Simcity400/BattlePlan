use std::collections::BTreeMap;

use app_state::app::{App, AppEvent};
use app_state::frame::{FramesEvent, Popover};
use app_state::layout::{Cell, Placement, PlacementId, Rect, ViewEntry, ViewRef};
use app_state::pages::{Edit, PagesEvent, Panel};
use egui::{Id, Order, Ui, Vec2};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kit};
use crate::icons::Icon;

pub use crate::popovers::{NO_COUNTRY_CHOICE, drafted, keep, matches, option_control, picker_groups, popover_name};

pub const EDIT: &str = "Edit Layout";
pub const EDIT_SHORT: &str = "Edit";
pub const SAVE_LAYOUT: &str = "Save Layout";
pub const DONE: &str = "Done";
pub const DISCARD: &str = "Discard";
pub const RESET: &str = "Reset";
pub const ADD_WIDGET: &str = "Add Widget";
pub const ADD_PAGE: &str = "Add Page";
pub const LAYOUT_MENU: &str = "Layout";
pub const RENAME: &str = "Rename Page…";
pub const DELETE_PAGE: &str = "Delete Page…";
pub const RESET_PAGES: &str = "Reset All Pages…";
pub const SAVE_NEW: &str = "Save as a New Layout";
pub const CANCEL: &str = "Cancel";
pub const CONFIRM_DELETE: &str = "Delete Page";
pub const UNDO: &str = "Undo";
pub const CLOSE: &str = "Close Settings";
pub const CLOSE_PICKER: &str = "Done Adding";
pub const CONFIRM_DISCARD: &str = "Discard Changes";
pub const CONFIRM_RESET: &str = "Reset Layout";
pub const ADD: &str = "Add";
pub const FIND_VIEW: &str = "Find a widget";
pub const NAME: &str = "Name";
pub const SAVE: &str = "Save";
pub const RESET_WIDGET: &str = "Reset Widget";
pub const REMOVE: &str = "Remove Widget";
pub const ADD_BELOW: &str = "Add Below";
pub const TITLE: &str = "Title";
pub const ZOOM: &str = "Zoom";
pub const NOT_AVAILABLE: &str = "Not available";
pub const MOVE_OR_RESIZE: &str = "Move or Resize";
pub const MOVE: &str = "Move";
pub const RESIZE: &str = "Resize";
pub const FOLLOW_HEADER: &str = "Follow Header Country";
pub const CLEAR_COUNTRY: &str = "Clear";
pub const CLEAR_COUNTRIES: &str = "Clear Selection";
pub const CHOICES: &str = "Choices";
pub const NOT_READ_YET: &str = "The choices come with this widget’s reading of the hour; it has not been read yet.";
pub const NOTHING_TO_CHOOSE: &str = "Nothing to choose at this hour.";
const CANCELLED: &str = "drag cancelled";
const TRAVEL: &str = "drag travel";
const CARD: &str = "edit card";
const CONTROL: &str = "edit control";
const GRIP: &str = "edit grip";
const CORNER: &str = "edit corner";
const GLIDE: &str = "edit placeholder glide";
const TRASH: &str = "edit focus trash";

pub struct CountryChooser<'a> {
    pub list: &'a [crate::header::Country],
    pub flags: &'a crate::components::ArtTextures,
    pub rows: Option<&'a RowChoices>,
    pub shown: Option<&'a str>,
}

pub type Listed = Result<std::sync::Arc<[views::choices::Listed]>, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct RowChoices {
    pub placement: PlacementId,
    pub options: BTreeMap<String, Listed>,
    pub groups: Option<crate::groups::Held>,
    pub hour: i32,
    pub within: BTreeMap<String, std::collections::BTreeSet<String>>,
}

impl CountryChooser<'_> {
    pub(crate) fn listed(&self, placement: PlacementId, option: &str) -> Option<&Listed> {
        self.rows.filter(|rows| rows.placement == placement).and_then(|rows| rows.options.get(option))
    }

    pub(crate) fn offered(&self, placement: PlacementId, option: &str, row: &views::choices::Listed, chosen: bool) -> bool {
        chosen || self.rows.filter(|rows| rows.placement == placement).and_then(|rows| rows.within.get(option)).is_none_or(|within| within.contains(&row.key))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpotControls {
    pub grip: Option<egui::Rect>,
    pub menu: Option<egui::Rect>,
    pub country: Option<egui::Rect>,
    pub time: Option<egui::Rect>,
    pub view_menu: Option<egui::Rect>,
    pub measure: Option<egui::Rect>,
    pub icon: Option<egui::Rect>,
    pub country_label: Option<String>,
    pub time_label: Option<String>,
    pub view_label: Option<String>,
    pub measure_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub placement: PlacementId,
    pub title: String,
    pub rect: egui::Rect,
    pub controls: SpotControls,
    pub table: Option<widget_table::Menu>,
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

pub fn toolbar(ui: &mut Ui, kit: &Kit, app: &App, medium: bool, narrow: bool, acts: &mut Vec<Act>) {
    if editing(app).is_none() {
        crate::popovers::layout_menu(ui, kit, app, medium, acts);
    }
    edit_buttons(ui, kit, app, narrow, acts);
}

pub fn edit_buttons(ui: &mut Ui, kit: &Kit, app: &App, narrow: bool, acts: &mut Vec<Act>) {
    let c = &kit.c;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = c.toolbar_gap;
        let Some((draft, _)) = editing(app) else {
            if !narrow && labelled_tool(ui, kit, Icon::Edit, EDIT_SHORT, EDIT, false).clicked() {
                acts.push(pages(PagesEvent::Edit));
            }
            return;
        };
        let page = app.pages().shown();
        let dirty = app.pages().dirty(page);
        if tool(ui, kit, Icon::Plus, ADD_WIDGET, true, false).clicked() {
            acts.push(pages(PagesEvent::Picker));
        }
        if draft != app.pages().catalogue().defaults(page).as_slice() && tool(ui, kit, Icon::Refresh, RESET, true, false).clicked() {
            acts.push(pages(PagesEvent::Reset));
        }
        if tool(ui, kit, Icon::Close, DISCARD, true, false).clicked() {
            acts.push(pages(PagesEvent::Discard));
        }
        if tool(ui, kit, Icon::Save, SAVE_LAYOUT, dirty, dirty).clicked() {
            acts.push(pages(PagesEvent::Done));
        }
        if labelled_tool(ui, kit, Icon::Check, DONE, DONE, true).clicked() {
            acts.push(pages(PagesEvent::Done));
        }
    });
}

pub fn arranging_extras(ui: &mut Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let Some((draft, _)) = editing(app) else { return };
    let page = app.pages().shown();
    if draft != app.pages().catalogue().defaults(page).as_slice() && tool(ui, kit, Icon::Refresh, RESET, true, false).clicked() {
        acts.push(pages(PagesEvent::Reset));
    }
    if tool(ui, kit, Icon::Close, DISCARD, true, false).clicked() {
        acts.push(pages(PagesEvent::Discard));
    }
}

fn tool_band(kit: &Kit, response: &egui::Response, enabled: bool) -> egui::Color32 {
    let c = &kit.c;
    if enabled && response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if enabled && (response.hovered() || response.has_focus()) {
        kit.ink(c.button_hover_band)
    } else {
        kit.ink(c.button_band)
    }
}

fn tool(ui: &mut Ui, kit: &Kit, icon: Icon, name: &str, enabled: bool, dirty: bool) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(c.button_height), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    let radius = kit.radius(c.control_radius);
    let painter = ui.painter();
    painter.rect(rect, radius, tool_band(kit, &response, enabled), egui::Stroke::new(c.control_stroke, kit.ink(c.control_line)), egui::StrokeKind::Inside);
    let ink = if dirty { kit.ink(c.guide_line) } else { kit.ink(c.button_ink) };
    let ink = if enabled { ink } else { ink.gamma_multiply(c.disabled_opacity) };
    crate::icons::paint(painter, egui::Rect::from_center_size(rect.center(), Vec2::splat(c.toolbar_icon_size)), icon, ink);
    if dirty {
        let dot = egui::Rect::from_min_size(egui::pos2(rect.right() - c.dirty_dot_inset - c.dirty_dot_size, rect.top() + c.dirty_dot_inset), Vec2::splat(c.dirty_dot_size));
        painter.rect_filled(dot, kit.radius(c.round_radius), kit.ink(c.guide_line));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Outside);
    }
    response.on_hover_text(name)
}

fn labelled_tool(ui: &mut Ui, kit: &Kit, icon: Icon, text: &str, name: &str, primary: bool) -> egui::Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(c.edit_button_width, c.button_height), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let radius = kit.radius(c.control_radius);
    let (band, ink) = if primary { (kit.ink(c.primary_band), kit.ink(c.primary_ink)) } else { (tool_band(kit, &response, true), kit.ink(c.button_ink)) };
    let line = if primary { egui::Stroke::NONE } else { egui::Stroke::new(c.control_stroke, kit.ink(c.control_line)) };
    let painter = ui.painter();
    painter.rect(rect, radius, band, line, egui::StrokeKind::Inside);
    let galley = painter.layout_no_wrap(text.to_owned(), kit.font(c.button_font), ink);
    let content = Vec2::new(c.toolbar_icon_size + c.edit_button_gap + galley.size().x, c.toolbar_icon_size.max(galley.size().y));
    let inner = egui::Align2::CENTER_CENTER.align_size_within_rect(content, rect);
    crate::icons::paint(painter, egui::Align2::LEFT_CENTER.align_size_within_rect(Vec2::splat(c.toolbar_icon_size), inner), icon, ink);
    painter.galley(egui::Align2::RIGHT_CENTER.align_size_within_rect(galley.size(), inner).min, galley, ink);
    if response.has_focus() {
        painter.rect_stroke(rect, radius, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Outside);
    }
    response.on_hover_text(name)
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

    fn rect(&self, cell: Cell) -> egui::Rect {
        let r = app_state::layout::cell_rect(cell, self.columns, self.width, self.metrics);
        egui::Rect::from_min_size(self.origin + Vec2::new(r.x, r.y), Vec2::new(r.w, r.h))
    }

    fn half_cell(&self) -> Vec2 {
        let one = self.rect(Cell { x: 0, y: 0, w: 1, h: 1 });
        one.center() - one.min
    }

    fn relative(&self, rect: egui::Rect) -> Rect {
        Rect { x: rect.min.x - self.origin.x, y: rect.min.y - self.origin.y, w: rect.width(), h: rect.height() }
    }

    fn absolute(&self, rect: Rect) -> egui::Rect {
        egui::Rect::from_min_size(self.origin + Vec2::new(rect.x, rect.y), Vec2::new(rect.w, rect.h))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lift {
    pub placement: PlacementId,
    pub cell: Cell,
    pub rect: Rect,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    from: egui::Pos2,
    cell: Cell,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    from: egui::Rect,
    to: egui::Rect,
    since: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Move(Way),
    Resize(Way),
    Start,
    End,
}

pub fn placed_at(cell: Cell) -> String {
    format!("column {}, row {}, {} by {}", cell.x + 1, cell.y + 1, cell.w, cell.h)
}

pub fn moved_to(cell: Cell) -> String {
    format!("Moved to column {}, row {}", cell.x + 1, cell.y + 1)
}

pub fn now_sized(cell: Cell) -> String {
    format!("Now {} by {}", cell.w, cell.h)
}

pub fn refused(title: &str, step: Step, min: app_state::layout::Size) -> String {
    match step {
        Step::Move(Way::Left) | Step::Start => format!("“{title}” is at the left edge"),
        Step::Move(Way::Right) | Step::End => format!("“{title}” is at the right edge"),
        Step::Move(Way::Up) => format!("“{title}” is at the top"),
        Step::Move(Way::Down) => format!("“{title}” is at the bottom"),
        Step::Resize(Way::Left) => format!("“{title}” is at its narrowest, {} columns", min.w),
        Step::Resize(Way::Up) => format!("“{title}” is at its shortest, {} rows", min.h),
        Step::Resize(Way::Right) => format!("“{title}” already reaches the right edge"),
        Step::Resize(Way::Down) => format!("“{title}” can’t get taller"),
    }
}

fn step_of(key: egui::Key, shift: bool) -> Option<Step> {
    let way = match key {
        egui::Key::ArrowLeft => Way::Left,
        egui::Key::ArrowRight => Way::Right,
        egui::Key::ArrowUp => Way::Up,
        egui::Key::ArrowDown => Way::Down,
        egui::Key::Home => return Some(Step::Start),
        egui::Key::End => return Some(Step::End),
        _ => return None,
    };
    Some(if shift { Step::Resize(way) } else { Step::Move(way) })
}

fn step_to(app: &App, placement: &Placement, step: Step) -> Option<(Cell, Vec<Placement>)> {
    let (draft, _) = editing(app)?;
    let (id, cell) = (placement.id, placement.cell);
    let columns = app_state::layout::COLUMNS;
    let changed = |target: Cell| app.pages().arranged_with(id, target).filter(|next| next != draft).map(|next| (target, next));
    match step {
        Step::Move(Way::Left) => cell.x.checked_sub(1).and_then(|x| changed(Cell { x, ..cell })),
        Step::Move(Way::Right) => (cell.x + cell.w < columns).then(|| Cell { x: cell.x + 1, ..cell }).and_then(changed),
        Step::Move(Way::Up) => cell.y.checked_sub(1).and_then(|y| changed(Cell { y, ..cell })),
        Step::Move(Way::Down) => {
            let floor = draft.iter().map(|placed| placed.cell.y.saturating_add(placed.cell.h)).max().unwrap_or(0);
            (cell.y.saturating_add(1)..=floor).find_map(|y| changed(Cell { y, ..cell }))
        }
        Step::Resize(Way::Left) => cell.w.checked_sub(1).filter(|w| *w > 0).and_then(|w| changed(Cell { w, ..cell })),
        Step::Resize(Way::Right) => (cell.x + cell.w < columns).then(|| Cell { w: cell.w + 1, ..cell }).and_then(changed),
        Step::Resize(Way::Up) => cell.h.checked_sub(1).filter(|h| *h > 0).and_then(|h| changed(Cell { h, ..cell })),
        Step::Resize(Way::Down) => cell.h.checked_add(1).and_then(|h| changed(Cell { h, ..cell })),
        Step::Start => (cell.x > 0).then_some(Cell { x: 0, ..cell }).and_then(changed),
        Step::End => (cell.x + cell.w < columns).then(|| Cell { x: columns - cell.w, ..cell }).and_then(changed),
    }
}

fn keyed(app: &App, title: &str, placement: &Placement, step: Step, acts: &mut Vec<Act>) {
    let id = placement.id;
    match step_to(app, placement, step) {
        Some((target, next)) => {
            let now = next.iter().find(|placed| placed.id == id).map_or(target, |placed| placed.cell);
            let (event, said) = match step {
                Step::Resize(_) => (PagesEvent::Resize(id, target.w, target.h), now_sized(now)),
                Step::Move(_) | Step::Start | Step::End => (PagesEvent::Move(id, target.x, target.y), moved_to(now)),
            };
            acts.push(pages(event));
            acts.push(Act::Announce(said));
        }
        None => acts.push(Act::Announce(refused(title, step, app.pages().catalogue().minimum(&placement.view)))),
    }
}

fn card_id(id: PlacementId) -> Id {
    Id::new((CARD, id.0))
}

fn interactive(parent: &mut Ui, id: Id, rect: egui::Rect, sense: egui::Sense, node: Id) -> Ui {
    let mut child = parent.new_child(egui::UiBuilder::new().id(id).max_rect(rect).sense(sense).accessibility_parent(node));
    child.expand_to_include_rect(rect);
    child
}

struct Drawn {
    rect: egui::Rect,
    hot: bool,
    focused: bool,
    resizing: bool,
}

#[expect(clippy::too_many_arguments, reason = "one card's edit frame reads its spot, placement, grid and the app, and writes acts")]
fn card(ui: &mut Ui, kit: &Kit, app: &App, spot: &Spot, placement: &Placement, grid: Option<&Grid>, region: Id, acts: &mut Vec<Act>) -> (Drawn, Option<Lift>) {
    let c = &kit.c;
    let id = placement.id;
    let title = &spot.title;
    let held = interactive(ui, card_id(id), spot.rect, egui::Sense::click(), region);
    let response = held.response();
    crate::access::edit_node(&held, &format!("{MOVE_OR_RESIZE} “{title}”"), Some(&placed_at(placement.cell)), false);
    drop(held);
    if response.clicked() {
        response.request_focus();
    }
    let controls = [
        (spot.controls.menu, Popover::Settings, format!("Configure {title}")),
        (spot.controls.country, Popover::Countries, format!("{title}: choose countries")),
        (spot.controls.time, Popover::Time, format!("{title}: time, {}", spot.controls.time_label.as_deref().unwrap_or_default())),
        (spot.controls.view_menu, Popover::View, format!("{title} view: {}", spot.controls.view_label.as_deref().unwrap_or_default())),
        (spot.controls.measure, Popover::Measure, format!("{title}: measure, {}", spot.controls.measure_label.as_deref().unwrap_or_default())),
    ];
    for (rect, popover, name) in controls {
        let Some(rect) = rect else { continue };
        let control = interactive(ui, Id::new((CONTROL, id.0, popover as u8)), rect, egui::Sense::click(), region);
        crate::access::edit_node(&control, &name, None, false);
        if control.response().clicked() {
            acts.push(Act::app(AppEvent::Frames(FramesEvent::Open(id, popover))));
        }
    }
    let grip = spot.controls.grip.map(|rect| {
        let grip = interactive(ui, Id::new((GRIP, id.0)), rect, egui::Sense::drag(), region);
        crate::access::edit_node(&grip, &format!("{MOVE} “{title}”"), None, true);
        grip.response()
    });
    let corner = egui::Rect::from_min_size(spot.rect.max - Vec2::splat(c.resize_handle_size), Vec2::splat(c.resize_handle_size));
    let corner = interactive(ui, Id::new((CORNER, id.0)), corner, egui::Sense::drag(), region);
    crate::access::edit_node(&corner, &format!("{RESIZE} “{title}”"), None, true);
    let corner = corner.response();
    let focused = response.has_focus();
    if focused {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let pressed: Vec<(egui::Key, bool)> = ui.input(|input| input.events.iter().filter_map(|event| match event {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, modifiers.shift)),
            _ => None,
        }).collect());
        for (key, shift) in pressed {
            match key {
                egui::Key::Enter | egui::Key::F2 => acts.push(Act::app(AppEvent::Frames(FramesEvent::Open(id, Popover::Settings)))),
                egui::Key::Delete => {
                    acts.push(Act::app(AppEvent::Frames(FramesEvent::Open(id, Popover::Settings))));
                    ui.data_mut(|data| data.insert_temp(Id::new(TRASH), id));
                }
                _ => {
                    if let Some(step) = step_of(key, shift) {
                        keyed(app, title, placement, step, acts);
                    }
                }
            }
        }
    }
    if let Some(by) = grip.as_ref().and_then(|grip| crate::access::stepped(ui, grip.id)) {
        keyed(app, title, placement, Step::Move(if by > 0 { Way::Right } else { Way::Left }), acts);
    }
    if let Some(by) = crate::access::stepped(ui, corner.id) {
        keyed(app, title, placement, Step::Resize(if by > 0 { Way::Right } else { Way::Left }), acts);
    }
    if grip.as_ref().is_some_and(|grip| grip.drag_started()) {
        response.request_focus();
    }
    if grip.as_ref().is_some_and(egui::Response::dragged) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if grip.as_ref().is_some_and(egui::Response::hovered) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    } else if corner.hovered() || corner.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    let mut lift = None;
    let mut resizing = false;
    if let Some(grid) = grid {
        if let Some(grip) = &grip {
            lift = dragging(ui, app, grip, false, placement, grid, acts).or(lift);
        }
        if let Some(sized) = dragging(ui, app, &corner, true, placement, grid, acts) {
            resizing = true;
            lift = Some(sized);
        }
    }
    let hot = response.contains_pointer();
    (Drawn { rect: spot.rect, hot, focused, resizing }, lift)
}

fn dragging(ui: &Ui, app: &App, response: &egui::Response, resizing: bool, placement: &Placement, grid: &Grid, acts: &mut Vec<Act>) -> Option<Lift> {
    let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let released = ui.input(|input| input.pointer.any_released() || !input.pointer.any_down());
    let cancelled = response.id.with(CANCELLED);
    let kept = response.id.with(TRAVEL);
    if (response.dragged() || response.drag_stopped()) && escape {
        ui.data_mut(|data| data.insert_temp(cancelled, true));
    }
    if ui.data(|data| data.get_temp::<bool>(cancelled).unwrap_or(false)) {
        ui.ctx().stop_dragging();
        if released {
            ui.data_mut(|data| data.remove::<bool>(cancelled));
            ui.data_mut(|data| data.remove::<Held>(kept));
        }
        return None;
    }
    let (pointer, origin) = ui.input(|input| (input.pointer.interact_pos(), input.pointer.press_origin()));
    if response.dragged()
        && let Some(from) = origin
    {
        ui.data_mut(|data| data.insert_temp(kept, Held { from, cell: placement.cell }));
    }
    let held = ui.data(|data| data.get_temp::<Held>(kept)).filter(|_| response.dragged() || response.drag_stopped())?;
    let release = ui.input(|input| input.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { pos, pressed: false, .. } => Some(*pos),
        _ => None,
    }));
    if response.drag_stopped() {
        ui.data_mut(|data| data.remove::<Held>(kept));
    }
    let at = if response.drag_stopped() { release.or(pointer) } else { pointer };
    let travel = at? - held.from;
    let cell = held.cell;
    let columns = app_state::layout::COLUMNS;
    let base = grid.rect(cell);
    let (rect, target) = if resizing {
        let min = app.pages().catalogue().minimum(&placement.view);
        let least = grid.rect(Cell { x: 0, y: 0, w: min.w, h: min.h }).size();
        let size = (base.size() + travel).max(least);
        let size = Vec2::new(size.x.min(grid.origin.x + grid.width - base.min.x).max(least.x), size.y);
        let (w, h) = grid.span(size);
        (egui::Rect::from_min_size(base.min, size), Cell { w: w.min(columns - cell.x).max(min.w), h: h.max(min.h), ..cell })
    } else {
        let rect = base.translate(travel);
        let (x, y) = grid.at(rect.min + grid.half_cell());
        (rect, Cell { x: x.min(columns - cell.w), y, ..cell })
    };
    if response.drag_stopped() {
        if released && target != cell {
            acts.push(pages(if resizing { PagesEvent::Resize(placement.id, target.w, target.h) } else { PagesEvent::Move(placement.id, target.x, target.y) }));
        }
        return None;
    }
    Some(Lift { placement: placement.id, cell: target, rect: grid.relative(rect) })
}

fn outside(painter: &egui::Painter, hole: egui::Rect, shapes: &[egui::Shape]) {
    let clip = painter.clip_rect();
    let bands = [
        egui::Rect::from_min_max(clip.min, egui::pos2(clip.max.x, hole.min.y)),
        egui::Rect::from_min_max(egui::pos2(clip.min.x, hole.max.y), clip.max),
        egui::Rect::from_min_max(egui::pos2(clip.min.x, hole.min.y), egui::pos2(hole.min.x, hole.max.y)),
        egui::Rect::from_min_max(egui::pos2(hole.max.x, hole.min.y), egui::pos2(clip.max.x, hole.max.y)),
    ];
    for band in bands.map(|band| band.intersect(clip)).into_iter().filter(|band| band.is_positive()) {
        let painter = painter.with_clip_rect(band);
        for shape in shapes {
            painter.add(shape.clone());
        }
    }
}

fn dots(painter: &egui::Painter, kit: &Kit, grid: &Grid, holes: &[egui::Rect]) {
    let c = &kit.c;
    let pitch = c.dot_pitch;
    if pitch.is_nan() || pitch <= 0.0 {
        return;
    }
    let clip = painter.clip_rect();
    let ink = kit.faded(c.dot_band, c.dot_opacity);
    let first = |from: f32, origin: f32| origin + ((from - origin) / pitch).floor() * pitch;
    let mut y = first(clip.top(), grid.origin.y);
    while y <= clip.bottom() {
        let mut x = first(clip.left(), grid.origin.x);
        while x <= clip.right() {
            let at = egui::pos2(x, y) + Vec2::splat(c.dot_size);
            if !holes.iter().any(|hole| hole.contains(at)) {
                painter.circle_filled(at, c.dot_size, ink);
            }
            x += pitch;
        }
        y += pitch;
    }
}

fn glide(ui: &Ui, kit: &Kit, target: egui::Rect) -> egui::Rect {
    let id = Id::new(GLIDE);
    let now = ui.input(|input| input.time);
    let motion = kit.tokens.motion.layout;
    let at = |glide: &Glide| {
        let t = if kit.reduced { 1.0 } else { motion.progress((now - glide.since) as f32) };
        (egui::Rect::from_min_max(glide.from.min.lerp(glide.to.min, t), glide.from.max.lerp(glide.to.max, t)), t)
    };
    let glide = match ui.data(|data| data.get_temp::<Glide>(id)) {
        Some(held) if held.to == target => held,
        Some(held) => Glide { from: at(&held).0, to: target, since: now },
        None => Glide { from: target, to: target, since: now },
    };
    ui.data_mut(|data| data.insert_temp(id, glide));
    let (rect, t) = at(&glide);
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    rect
}

fn placeholder(painter: &egui::Painter, kit: &Kit, rect: egui::Rect, lifted: egui::Rect) {
    let c = &kit.c;
    let radius = kit.radius(c.overlay_radius);
    let mut path = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(&mut path, rect, radius.into());
    if let Some(first) = path.first().copied() {
        path.push(first);
    }
    let mut shapes = vec![egui::Shape::rect_filled(rect, radius, kit.ink(c.placeholder_band))];
    shapes.extend(egui::Shape::dashed_line(&path, egui::Stroke::new(c.guide_stroke, kit.faded(c.guide_line, c.edit_line_opacity)), c.dash_length, c.dash_gap));
    outside(painter, lifted, &shapes);
}

fn corner_mark(kit: &Kit, rect: egui::Rect) -> egui::Shape {
    let c = &kit.c;
    let edge = rect.max - Vec2::splat(c.resize_mark_inset);
    let bend = c.resize_mark_radius.min(c.resize_mark_size);
    let mut path = vec![edge - Vec2::new(0.0, c.resize_mark_size)];
    egui::epaint::tessellator::path::add_circle_quadrant(&mut path, edge - Vec2::splat(bend), bend, 0.0);
    path.push(edge - Vec2::new(c.resize_mark_size, 0.0));
    egui::Shape::line(path, egui::Stroke::new(c.resize_mark_stroke, kit.faded(c.guide_line, c.resize_mark_opacity)))
}

fn lifted_frame(painter: &egui::Painter, kit: &Kit, rect: egui::Rect) {
    let c = &kit.c;
    let radius = kit.radius(scene_style::RadiusRole::Panel);
    let shadows: Vec<egui::Shape> = kit.tokens.elevation.get(scene_style::ElevationRole::Lifted).iter().map(|layer| crate::components::shadow_of(layer).as_shape(rect, radius).into()).collect();
    outside(painter, rect, &shadows);
    painter.rect_stroke(rect, radius, egui::Stroke::new(c.guide_stroke, kit.ink(c.guide_line)), egui::StrokeKind::Outside);
}

fn edit_spot(ui: &mut Ui, kit: &Kit, app: &App, draft: &[Placement], spots: &[Spot], grid: Option<&Grid>, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let region = crate::access::region();
    let mut cards: Vec<(&Spot, &Placement)> = spots.iter().filter_map(|spot| draft.iter().find(|placement| placement.id == spot.placement).map(|placement| (spot, placement))).collect();
    cards.sort_by(|(a, _), (b, _)| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
    let mut drawn = Vec::with_capacity(cards.len());
    let mut lift = None;
    for (spot, placement) in &cards {
        let (state, lifted) = card(ui, kit, app, spot, placement, grid, region, acts);
        drawn.push((placement.id, state));
        lift = lifted.or(lift);
    }
    focus_trash(ui, app);
    let painter = ui.painter().clone();
    let Some(grid) = grid else { return };
    let preview = lift.and_then(|lift| app.pages().arranged_with(lift.placement, lift.cell));
    for (id, state) in &mut drawn {
        if let Some(cell) = preview.as_ref().and_then(|preview| preview.iter().find(|placed| placed.id == *id)).map(|placed| placed.cell) {
            state.rect = grid.rect(cell);
        }
        if let Some(lift) = lift.filter(|lift| lift.placement == *id) {
            state.rect = grid.absolute(lift.rect);
        }
    }
    let holes: Vec<egui::Rect> = drawn.iter().map(|(_, state)| state.rect).collect();
    dots(&painter, kit, grid, &holes);
    let lifted = lift.and_then(|lift| drawn.iter().find(|(id, _)| *id == lift.placement).map(|(_, state)| state.rect));
    match (lift, lifted) {
        (Some(lift), Some(lifted)) => {
            let target = preview.as_ref().and_then(|preview| preview.iter().find(|placed| placed.id == lift.placement)).map_or(lift.cell, |placed| placed.cell);
            let target = grid.rect(target);
            let shown = glide(ui, kit, target.translate(-grid.origin.to_vec2())).translate(grid.origin.to_vec2());
            placeholder(&painter, kit, shown, lifted);
            acts.push(Act::Lifted(lift));
        }
        _ => ui.data_mut(|data| data.remove::<Glide>(Id::new(GLIDE))),
    }
    let radius = kit.radius(scene_style::RadiusRole::Panel);
    let mut under = Vec::new();
    for (id, state) in &drawn {
        let raised = lift.is_some_and(|lift| lift.placement == *id);
        if raised {
            continue;
        }
        let line = if state.hot { kit.ink(c.edit_hover_line) } else { kit.faded(c.guide_line, c.edit_line_opacity) };
        under.push(egui::Shape::rect_stroke(state.rect, radius, egui::Stroke::new(c.control_stroke, line), egui::StrokeKind::Inside));
        if state.focused {
            under.push(egui::Shape::rect_stroke(state.rect, radius, egui::Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Outside));
        }
        if state.hot || state.focused {
            under.push(corner_mark(kit, state.rect));
        }
    }
    match lifted {
        Some(lifted) => outside(&painter, lifted, &under),
        None => {
            for shape in under {
                painter.add(shape);
            }
        }
    }
    if let Some((_, state)) = lift.and_then(|lift| drawn.iter().find(|(id, _)| *id == lift.placement)) {
        lifted_frame(&painter, kit, state.rect);
        if state.resizing {
            painter.add(corner_mark(kit, state.rect));
        }
    }
}

fn focus_trash(ui: &Ui, app: &App) {
    let wanted = ui.data(|data| data.get_temp::<PlacementId>(Id::new(TRASH)));
    match app.frames() {
        app_state::frame::Frames::Open { placement, popover: Popover::Settings, .. } => {
            if wanted == Some(*placement) {
                ui.data_mut(|data| {
                    data.remove::<PlacementId>(Id::new(TRASH));
                    data.insert_temp(Id::new(kit_ui::FOCUS_DELETE), true);
                });
            }
        }
        _ => ui.data_mut(|data| data.remove::<bool>(Id::new(kit_ui::FOCUS_DELETE))),
    }
}

pub fn own_views(kind: &str) -> Vec<(ViewRef, String, crate::icons::Icon)> {
    crate::catalogue::kin(kind).into_iter().map(|view| (crate::catalogue::view_ref(view), crate::catalogue::view_label(view).to_owned(), crate::catalogue::view_icon(view))).collect()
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
            edit_spot(ui, kit, app, draft, spots, cells, acts);
        });
        crate::popovers::panel_overlays(ctx, kit, app, panel, unavailable, acts);
    }
    crate::popovers::page_task_overlay(ctx, kit, app, acts);
    crate::popovers::frame_overlay(ctx, kit, app, spots, grid, chooser, icon_menu, pointer, acts);
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use app_state::layout::PlacementId;

    use super::{CountryChooser, RowChoices};

    #[test]
    fn the_row_picker_offers_only_the_rows_within_the_scope_and_always_a_chosen_one() {
        let row = |key: &str| views::choices::Listed { key: key.into(), label: key.into(), art: None, group: None };
        let rows = RowChoices {
            placement: PlacementId(4),
            options: BTreeMap::new(),
            groups: None,
            hour: 0,
            within: BTreeMap::from([("leader".to_owned(), BTreeSet::from(["11".to_owned(), "12".to_owned()]))]),
        };
        let flags = BTreeMap::new();
        let chooser = CountryChooser { list: &[], flags: &flags, rows: Some(&rows), shown: None };
        let offered = |placement: u32, option: &str, key: &str, chosen: bool| chooser.offered(PlacementId(placement), option, &row(key), chosen);
        assert!(offered(4, "leader", "11", false), "a row of the scope's countries is offered");
        assert!(!offered(4, "leader", "31", false), "a row of another country is not");
        assert!(offered(4, "leader", "31", true), "a chosen row stays in the list so it can be cleared");
        assert!(offered(4, "division", "31", false), "an option with no scope offers every row");
        assert!(offered(5, "leader", "31", false), "another widget's scope filters nothing here");
    }
}
