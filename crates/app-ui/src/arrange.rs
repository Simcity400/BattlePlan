
use app_state::app::{App, AppEvent};
use app_state::frame::{FramesEvent, Popover};
use app_state::layout::{Cell, Placement, PlacementId, ViewRef};
use app_state::pages::{PagesEvent, Panel};
use egui::{Id, Order, Ui, Vec2};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kit};

pub use crate::popovers::{NO_COUNTRY_CHOICE, drafted, keep, option_control, popover_name};

pub const EDIT: &str = "Edit Layout";
pub const SAVE_LAYOUT: &str = "Save Layout";
pub const DONE: &str = "Done";
pub const DISCARD: &str = "Discard";
pub const RESET: &str = "Reset";
pub const ADD_WIDGET: &str = "Add Widget";
pub const ADD_PAGE: &str = "Add Page";
pub const RENAME: &str = "Rename Page…";
pub const DELETE_PAGE: &str = "Delete Page…";
pub const RESET_PAGES: &str = "Reset All Pages…";
pub const SAVE_AS_PAGE: &str = "Save As A New Page…";
pub const CANCEL: &str = "Cancel";
pub const CONFIRM_DELETE: &str = "Delete Page";
pub const UNDO: &str = "Undo";
pub const CLOSE: &str = "Close Settings";
pub const CLOSE_PICKER: &str = "Done Adding";
pub const CONFIRM_DISCARD: &str = "Discard Changes";
pub const CONFIRM_RESET: &str = "Reset Layout";
pub const ADD: &str = "Add";
pub const FIND_VIEW: &str = "Find A Widget";
pub const NAME: &str = "Name";
pub const SAVE: &str = "Save";
pub const RESET_WIDGET: &str = "Reset Widget";
pub const REMOVE: &str = "Remove Widget";
pub const ADD_AS_WIDGET: &str = "Add As Widget";
pub const TITLE: &str = "Title";
pub const ZOOM: &str = "Zoom";
pub const MOVE_OR_RESIZE: &str = "Move or Resize";
pub const MOVE: &str = "Move";
pub const RESIZE: &str = "Resize";
pub const FOLLOW_HEADER: &str = "Follow Header Country";
pub const CLEAR_COUNTRY: &str = "Clear";
pub const EVERY_COUNTRY: &str = "Every Country";
pub const CLEAR_COUNTRIES: &str = "Clear Selection";
pub const CHOICES: &str = "Choices";
pub const NOT_READ_YET: &str = "The choices come with this widget’s reading of the hour; it has not been read yet.";
pub const NOTHING_TO_CHOOSE: &str = "Nothing To Choose At This Hour";
const CANCELLED: &str = "drag cancelled";
const TRAVEL: &str = "drag travel";
const CARD: &str = "edit card";
const CONTROL: &str = "edit control";
const GRIP: &str = "edit grip";
const CORNER: &str = "edit corner";
const TRASH: &str = "edit focus trash";

pub struct CountryChooser<'a> {
    pub list: &'a [crate::header::Country],
    pub rows: Option<&'a RowChoices>,
    pub shown: Option<&'a str>,
    pub name: &'a dyn Fn(&Placement, &str) -> Option<String>,
}

pub use app_base::ui_types::Listed;

pub use app_base::ui_types::RowChoices;

impl CountryChooser<'_> {
    pub(crate) fn listed(&self, placement: PlacementId, option: &str) -> Option<&Listed> {
        self.rows.filter(|rows| rows.placement == placement).and_then(|rows| rows.options.get(option))
    }

    pub(crate) fn offered(&self, placement: PlacementId, option: &str, row: &views::choices::Listed, chosen: bool) -> bool {
        chosen || self.rows.filter(|rows| rows.placement == placement).and_then(|rows| rows.within.get(option)).is_none_or(|within| within.contains(&row.key))
    }
}

pub use app_base::ui_types::SpotControls;

pub use app_base::ui_types::Spot;

pub use app_base::chrome_host::editing;

fn pages(event: PagesEvent) -> Act {
    Act::app(AppEvent::Pages(event))
}

pub use app_base::chrome_host::{grid_width, inset};

pub use app_base::ui_types::Grid;

pub use app_base::ui_types::Lift;

#[derive(Clone, Copy, Debug)]
struct Held {
    from: egui::Pos2,
    scroll: f32,
    cell: Cell,
    target: Cell,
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
    format!("{} across, row {}, {} wide by {} rows", cell.x, cell.y + 1, cell.w, cell.h)
}

pub fn moved_to(cell: Cell) -> String {
    format!("Moved to {} across, row {}", cell.x, cell.y + 1)
}

pub fn now_sized(cell: Cell) -> String {
    format!("Now {} wide by {} rows", cell.w, cell.h)
}

pub fn refused(title: &str, step: Step, least_rows: u16) -> String {
    match step {
        Step::Move(Way::Left) | Step::Start => format!("“{title}” is at the left edge"),
        Step::Move(Way::Right) | Step::End => format!("“{title}” is at the right edge"),
        Step::Move(Way::Up) => format!("“{title}” is at the top"),
        Step::Move(Way::Down) => format!("“{title}” is at the bottom"),
        Step::Resize(Way::Left) => format!("“{title}” is at its narrowest"),
        Step::Resize(Way::Up) => format!("“{title}” is at its shortest, {least_rows} rows"),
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

fn grid_cells(draft: &[Placement]) -> Vec<Cell> {
    draft.iter().map(|placed| placed.cell).collect()
}

fn step_to(app: &App, grid: &Grid, placement: &Placement, step: Step) -> Option<(Cell, Vec<Placement>)> {
    use app_state::layout::Share;
    let draft = app.pages().fitted(grid.page);
    let (id, cell) = (placement.id, placement.cell);
    let changed = |target: Cell| app.pages().preview(grid.page, &draft, id, target).map(|next| (target, next));
    let stops = grid.page.stops(&grid_cells(&draft));
    let last = Share::WHOLE.minus(cell.w);
    let lefts = || stops.iter().copied().filter(|x| *x <= last).chain([last]);
    let right = cell.right();
    match step {
        Step::Move(Way::Left) => lefts().filter(|x| *x < cell.x).max().and_then(|x| changed(Cell { x, ..cell })),
        Step::Move(Way::Right) => lefts().filter(|x| *x > cell.x).min().and_then(|x| changed(Cell { x, ..cell })),
        Step::Move(Way::Up) => cell.y.checked_sub(1).and_then(|y| changed(Cell { y, ..cell })),
        Step::Move(Way::Down) => {
            let floor = draft.iter().map(|placed| placed.cell.y.saturating_add(placed.cell.h)).max().unwrap_or(0);
            (cell.y.saturating_add(1)..=floor).find_map(|y| changed(Cell { y, ..cell }))
        }
        Step::Resize(Way::Left) => stops.iter().copied().filter(|edge| *edge > cell.x && *edge < right).map(|edge| edge.minus(cell.x)).filter(|w| grid.page.holds(*w)).max().and_then(|w| changed(Cell { w, ..cell })),
        Step::Resize(Way::Right) => stops.iter().copied().find(|edge| *edge > right && *edge <= Share::WHOLE).and_then(|edge| changed(Cell { w: edge.minus(cell.x), ..cell })),
        Step::Resize(Way::Up) => cell.h.checked_sub(1).filter(|h| *h > 0).and_then(|h| changed(Cell { h, ..cell })),
        Step::Resize(Way::Down) => cell.h.checked_add(1).and_then(|h| changed(Cell { h, ..cell })),
        Step::Start => (cell.x > Share::ZERO).then_some(Cell { x: Share::ZERO, ..cell }).and_then(changed),
        Step::End => (cell.x < last).then_some(Cell { x: last, ..cell }).and_then(changed),
    }
}

fn keyed(app: &App, grid: &Grid, title: &str, placement: &Placement, step: Step, acts: &mut Vec<Act>) {
    let id = placement.id;
    match step_to(app, grid, placement, step) {
        Some((target, next)) => {
            let now = next.iter().find(|placed| placed.id == id).map_or(target, |placed| placed.cell);
            let (event, said) = match step {
                Step::Resize(_) => (PagesEvent::Resize(id, target.w, target.h), now_sized(now)),
                Step::Move(_) | Step::Start | Step::End => (PagesEvent::Move(id, target.x, target.y), moved_to(now)),
            };
            acts.push(pages(event));
            acts.push(Act::Announce(said));
        }
        None => acts.push(Act::Announce(refused(title, step, app.pages().catalogue().least_rows(&placement.view)))),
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
    hot: bool,
    focused: bool,
    shown: egui::Rect,
    live: Option<egui::Rect>,
    cell: Cell,
}

#[expect(clippy::too_many_arguments, reason = "one card's edit frame reads its spot, placement, grid and the app, and writes acts")]
fn card(ui: &mut Ui, kit: &Kit, app: &App, spot: &Spot, placement: &Placement, grid: &Grid, region: Id, acts: &mut Vec<Act>) -> (Drawn, Option<Lift>) {
    let c = &kit.c;
    let id = placement.id;
    let title = &spot.title;
    let held = interactive(ui, card_id(id), spot.rect, egui::Sense::click(), region);
    let response = held.response();
    crate::access::edit_node(&held, &format!("{MOVE_OR_RESIZE} “{title}”"), Some(&placed_at(placement.cell)), false);
    drop(held);
    // The header owns drags. Buttons registered above it take clicks while
    // egui waits for the pointer to cross its normal drag threshold.
    let mut header = spot.rect;
    header.set_height(kit.bar.min(header.height()));
    let grip = interactive(ui, Id::new((GRIP, id.0)), header, egui::Sense::click_and_drag(), region);
    crate::access::edit_node(&grip, &format!("{MOVE} “{title}”"), None, true);
    let grip = grip.response().on_hover_cursor(egui::CursorIcon::Grab);
    if response.clicked() || grip.clicked() {
        response.request_focus();
    }
    let mut controls: Vec<(egui::Rect, Popover, String)> = [
        (spot.controls.menu, Popover::Settings, format!("Configure {title}")),
        (spot.controls.country, Popover::Countries, format!("{title}: choose countries")),
        (spot.controls.time, Popover::Time, format!("{title}: time, {}", spot.controls.time_label.as_deref().unwrap_or_default())),
        (spot.controls.view_menu, Popover::View, format!("{title} view: {}", spot.controls.view_label.as_deref().unwrap_or_default())),
        (spot.controls.measure, Popover::Measure, format!("{title}: measure, {}", spot.controls.measure_label.as_deref().unwrap_or_default())),
    ]
    .into_iter()
    .filter_map(|(rect, popover, name)| rect.map(|rect| (rect, popover, name)))
    .collect();
    controls.sort_by(|a, b| a.0.left().total_cmp(&b.0.left()));
    for (rect, popover, name) in controls {
        let control = interactive(ui, Id::new((CONTROL, id.0, popover as u8)), rect, egui::Sense::click(), region);
        crate::access::edit_node(&control, &name, None, false);
        if control.response().on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            acts.push(Act::app(AppEvent::Frames(FramesEvent::Open(id, popover))));
        }
    }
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
                        keyed(app, grid, title, placement, step, acts);
                    }
                }
            }
        }
    }
    if let Some(by) = crate::access::stepped(ui, grip.id) {
        keyed(app, grid, title, placement, Step::Move(if by > 0 { Way::Right } else { Way::Left }), acts);
    }
    if let Some(by) = crate::access::stepped(ui, corner.id) {
        keyed(app, grid, title, placement, Step::Resize(if by > 0 { Way::Right } else { Way::Left }), acts);
    }
    if corner.drag_started() || grip.drag_started() {
        response.request_focus();
    }
    if grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if corner.hovered() || corner.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    let moved = dragging(ui, kit, app, &grip, false, placement, grid, acts);
    let sized = dragging(ui, kit, app, &corner, true, placement, grid, acts);
    let hot = response.contains_pointer();
    let base = grid.rect(placement.cell);
    let travel = |response: &egui::Response| response.dragged().then(|| ui.data(|data| data.get_temp::<Vec2>(response.id.with(LIVE)))).flatten();
    let live = match (travel(&grip), travel(&corner)) {
        (Some(by), _) => Some(base.translate(by)),
        (None, Some(by)) => Some(egui::Rect::from_min_max(base.min, base.max + by)),
        _ => None,
    };
    (Drawn { hot, focused, shown: spot.rect, live, cell: placement.cell }, sized.or(moved))
}

fn dragging(ui: &Ui, kit: &Kit, app: &App, response: &egui::Response, resizing: bool, placement: &Placement, grid: &Grid, acts: &mut Vec<Act>) -> Option<Lift> {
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
        if response.drag_started() {
            let held = Held { from, scroll: page_scroll(ui), cell: placement.cell, target: placement.cell };
            ui.data_mut(|data| data.insert_temp(kept, held));
        }
        if let Some(at) = pointer.filter(|at| at.distance(from) > kit.c.edit_scroll_edge) {
            autoscroll(ui, kit, at);
        }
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
    let cell = held.cell;
    let moved = at? - held.from + Vec2::new(0.0, page_scroll(ui) - held.scroll);
    let draft = app.pages().fitted(grid.page);
    let cells = grid_cells(&draft);
    let rows = app.pages().catalogue().least_rows(&placement.view).max(1);
    let (travel, target) = drag_geometry(grid, &cells, held, moved, resizing, rows);
    if !response.drag_stopped() {
        acts.push(Act::Dragged { placement: placement.id, travel: [travel.x, travel.y], resizing });
        ui.data_mut(|data| data.insert_temp(response.id.with(LIVE), travel));
    }
    if response.dragged() && target != held.target {
        ui.data_mut(|data| data.insert_temp(kept, Held { target, ..held }));
    }
    if target == cell {
        return None;
    }
    let lift = Lift { placement: placement.id, cell: target };
    if response.drag_stopped() {
        if !released {
            return None;
        }
        acts.push(pages(if resizing { PagesEvent::Resize(placement.id, target.w, target.h) } else { PagesEvent::Move(placement.id, target.x, target.y) }));
    } else {
        acts.push(Act::Lifted(lift));
    }
    Some(lift)
}

fn drag_geometry(grid: &Grid, cells: &[Cell], held: Held, moved: Vec2, resizing: bool, rows: u16) -> (Vec2, Cell) {
    let cell = held.cell;
    let base = grid.rect(cell);
    let previous = grid.rect(held.target);
    let right = grid.origin.x + grid.page.width;
    // A new stop must be closer by one gutter before the preview changes.
    let keep = |at: f32, old: f32, new: f32| (at - old).abs() <= (at - new).abs() + grid.page.metrics.gap;
    if resizing {
        let minimum = grid.rect(Cell { w: grid.page.reach(cells, cell.x, 0.0), h: rows, ..cell });
        let mut corner = (base.max + moved).max(minimum.max);
        corner.x = corner.x.min(right);
        let w = grid.page.reach(cells, cell.x, grid.right_share_at(corner.x));
        let h = grid.rows_in(corner.y - base.top()).max(rows);
        let mut target = Cell { w, h, ..cell };
        let next = grid.rect(target);
        if keep(corner.x, previous.right(), next.right()) {
            target.w = held.target.w;
        }
        if keep(corner.y, previous.bottom(), next.bottom()) {
            target.h = held.target.h;
        }
        return (corner - base.max, target);
    }
    let mut at = (base.min + moved).max(grid.origin);
    at.x = at.x.min((right - base.width()).max(grid.origin.x));
    let nearest = Cell { x: grid.page.landing(cells, cell.w, grid.share_at(at.x)), y: grid.row_at(at.y), ..cell };
    let mut target = swap_target(grid, cells, cell, nearest, at);
    let next = grid.rect(target);
    if keep(at.x, previous.left(), next.left()) {
        target.x = held.target.x;
    }
    if keep(at.y, previous.top(), next.top()) {
        target.y = held.target.y;
    }
    (at - base.min, target)
}

fn swap_target(grid: &Grid, cells: &[Cell], from: Cell, nearest: Cell, at: egui::Pos2) -> Cell {
    // Crossing a row of interchangeable slots should move just the two cards.
    // Keep the finer column stops when the destination is free.
    let rect = grid.rect(nearest);
    let mut best = from;
    let mut occupied = false;
    for &other in cells {
        if other == from || other.w != from.w || other.h != from.h {
            continue;
        }
        let slot = grid.rect(other);
        if !rect.intersects(slot) {
            continue;
        }
        occupied = true;
        if slot.min.distance_sq(at) < grid.rect(best).min.distance_sq(at) {
            best = other;
        }
    }
    let centre = at + rect.size() * 0.5;
    if occupied && grid.rect(best).expand(grid.page.metrics.gap).contains(centre) { best } else { nearest }
}

fn dots(painter: &egui::Painter, kit: &Kit, grid: &Grid, cells: &[Cell], tiles: &[(PlacementId, egui::Rect)]) {
    let c = &kit.c;
    let gap = grid.page.metrics.gap;
    let pitch = grid.page.metrics.row + gap;
    if !pitch.is_finite() || pitch <= 0.0 {
        return;
    }
    let clip = painter.clip_rect();
    let ink = kit.faded(c.dot_band, c.dot_opacity);
    let origin = grid.origin - Vec2::splat(gap.midpoint(0.0));
    let first = ((clip.top() - origin.y) / pitch).ceil();
    let last = ((clip.bottom() - origin.y) / pitch).floor();
    for stop in grid.page.stops(cells) {
        let x = origin.x + stop.of(grid.page.width + gap);
        for row in first as i32..=last as i32 {
            let at = egui::pos2(x, origin.y + pitch * row as f32);
            if !tiles.iter().any(|(_, tile)| tile.contains(at)) {
                painter.circle_filled(at, c.dot_size, ink);
            }
        }
    }
}

fn corner_mark(kit: &Kit, rect: egui::Rect, active: bool) -> egui::Shape {
    let c = &kit.c;
    let edge = rect.max - Vec2::splat(c.resize_mark_inset);
    let bend = c.resize_mark_radius.min(c.resize_mark_size);
    let mut path = vec![edge - Vec2::new(0.0, c.resize_mark_size)];
    egui::epaint::tessellator::path::add_circle_quadrant(&mut path, edge - Vec2::splat(bend), bend, 0.0);
    path.push(edge - Vec2::new(c.resize_mark_size, 0.0));
    let opacity = if active { c.resize_mark_opacity } else { c.edit_line_opacity };
    egui::Shape::line(path, egui::Stroke::new(c.resize_mark_stroke, kit.faded(c.guide_line, opacity)))
}

fn edit_spot(ui: &mut Ui, kit: &Kit, app: &App, spots: &[Spot], mut grid: Grid, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let region = crate::access::region();
    let scroll_shift = ui.clip_rect().top() - page_scroll(ui) - grid.origin.y;
    grid.origin.y += scroll_shift;
    let draft = app.pages().fitted(grid.page);
    let mut cards: Vec<(&Spot, &Placement)> = spots.iter().filter_map(|spot| draft.iter().find(|placement| placement.id == spot.placement).map(|placement| (spot, placement))).collect();
    cards.sort_by(|(a, _), (b, _)| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
    let mut drawn = Vec::with_capacity(cards.len());
    let mut lift = None;
    for (spot, placement) in &cards {
        let (mut state, lifted) = card(ui, kit, app, spot, placement, &grid, region, acts);
        state.shown = state.shown.translate(Vec2::new(0.0, scroll_shift));
        drawn.push((placement.id, state));
        lift = lifted.or(lift);
    }
    focus_trash(ui, app);
    let mut painter = ui.painter().clone();
    let preview = lift.and_then(|lift| app.pages().preview(grid.page, &draft, lift.placement, lift.cell));
    let layout = preview.as_deref().unwrap_or(&draft);
    let rects: Vec<_> = layout.iter().map(|placement| (placement.id, grid.rect(placement.cell))).collect();
    let held = drawn.iter().find_map(|(id, state)| state.live.map(|live| (*id, live, state.cell)));
    let covered: Vec<_> = drawn.iter().map(|(id, state)| (*id, state.live.unwrap_or(state.shown))).collect();
    dots(&painter, kit, &grid, &grid_cells(&draft), &covered);
    // Focus, reveal and drag strokes extend into the existing dashboard gutter.
    // Only the painter needs that room. Hit testing and edge scrolling use the viewport.
    painter.set_clip_rect(ui.clip_rect().expand2(Vec2::new(0.0, grid.page.metrics.gap)));
    let revealed = revealing(ui, kit, &grid, &rects);
    let radius = kit.radius(scene_style::RadiusRole::Panel);
    // During a swap or undo, the other widget's border can pass through
    // the focused widget until both arrive in their new slots.
    let front = held.map(|(id, rect, _)| (id, rect)).or_else(|| drawn.iter().find(|(_, state)| state.focused).map(|(id, state)| (*id, state.shown)));
    let mut shapes: Vec<egui::Shape> = Vec::new();
    for (id, state) in &drawn {
        if held.is_some_and(|(lifted, ..)| lifted == *id) {
            continue;
        }
        let rect = state.shown;
        let hot = state.hot && held.is_none();
        if revealed == Some(*id) {
            shapes.push(egui::Shape::rect_stroke(rect, radius, egui::Stroke::new(c.catalogue_reveal_stroke, kit.ink(c.guide_line)), egui::StrokeKind::Outside));
        }
        if state.focused {
            shapes.extend(chrome_controls::focus::ring_shapes(&kit.tokens, rect, radius, false));
        } else {
            let line = if hot { kit.ink(c.guide_line) } else { kit.faded(c.guide_line, c.edit_line_opacity) };
            shapes.push(egui::Shape::rect_stroke(rect, radius, egui::Stroke::new(c.control_stroke, line), egui::StrokeKind::Inside));
        }
        if held.is_none() {
            shapes.push(corner_mark(kit, rect, hot || state.focused));
        }
        if let Some((top, cover)) = front && top != *id && cover.intersects(rect) {
            for piece in outside(cover, painter.clip_rect()).into_iter().filter(|piece| piece.intersects(rect) && piece.is_positive()) {
                painter.with_clip_rect(piece).extend(shapes.iter().cloned());
            }
            shapes.clear();
        } else {
            painter.extend(shapes.drain(..));
        }
    }
    let Some((id, live, from)) = held else { return };
    let Some(&(_, cell)) = rects.iter().find(|(placement, _)| *placement == id) else { return };
    let time = if kit.reduced { 0.0 } else { std::time::Duration::from_millis(u64::from(c.placeholder_glide_ms)).as_secs_f32() };
    let key = (PLACEHOLDER, id.0, from.x.to_string(), from.y);
    let glide = |side: &str, to: f32| ui.ctx().animate_value_with_time(Id::new((key.clone(), side)), to, time);
    let target = egui::Rect::from_min_max(egui::pos2(glide("left", cell.min.x), glide("top", cell.min.y)), egui::pos2(glide("right", cell.max.x), glide("bottom", cell.max.y)));
    lifted(&painter, kit, live, target, radius);
}

const LIVE: &str = "live travel";
const PLACEHOLDER: &str = "drop placeholder";
pub const EDIT_AUTOSCROLL: &str = "edit autoscroll";
pub const PAGE_SCROLL: &str = "page scroll";

fn page_scroll(ui: &Ui) -> f32 {
    ui.data(|data| data.get_temp::<f32>(Id::new(PAGE_SCROLL))).unwrap_or(0.0)
}

fn autoscroll(ui: &Ui, kit: &Kit, at: egui::Pos2) {
    let (edge, rate) = (kit.c.edit_scroll_edge, kit.c.edit_scroll_speed);
    let view = ui.clip_rect();
    let into = |depth: f32| (edge - depth).clamp(0.0, edge) / edge;
    let speed = into(at.y - view.top()) - into(view.bottom() - at.y);
    if speed != 0.0 {
        let dt = ui.input(|input| input.stable_dt);
        ui.data_mut(|data| data.insert_temp(Id::new(EDIT_AUTOSCROLL), speed * speed.abs() * rate * dt));
        ui.ctx().request_repaint();
    }
}

fn outside(rect: egui::Rect, view: egui::Rect) -> [egui::Rect; 4] {
    let (l, r) = (rect.left().clamp(view.left(), view.right()), rect.right().clamp(view.left(), view.right()));
    [
        egui::Rect::from_min_max(view.min, egui::pos2(view.right(), rect.top().max(view.top()))),
        egui::Rect::from_min_max(egui::pos2(view.left(), rect.bottom().min(view.bottom())), view.max),
        egui::Rect::from_min_max(egui::pos2(view.left(), rect.top()), egui::pos2(l, rect.bottom())),
        egui::Rect::from_min_max(egui::pos2(r, rect.top()), egui::pos2(view.right(), rect.bottom())),
    ]
}

fn rounded(rect: egui::Rect, radius: egui::CornerRadius) -> Vec<egui::Pos2> {
    let mut path = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(&mut path, rect, radius.into());
    if let Some(&first) = path.first() {
        path.push(first);
    }
    path
}

fn lifted(painter: &egui::Painter, kit: &Kit, live: egui::Rect, target: egui::Rect, radius: egui::CornerRadius) {
    let c = &kit.c;
    let accent = kit.ink(c.guide_line);
    let shadows: Vec<egui::Shape> = kit.tokens.elevation.get(scene_style::ElevationRole::Lifted).iter().map(|layer| chrome_controls::style::shadow_of(layer).as_shape(live, radius).into()).collect();
    for piece in outside(live, painter.clip_rect()).into_iter().filter(|piece| piece.is_positive()) {
        let under = painter.with_clip_rect(piece.intersect(painter.clip_rect()));
        under.extend(shadows.iter().cloned());
        under.rect_filled(target, radius, kit.ink(c.placeholder_band));
        under.extend(egui::Shape::dashed_line(&rounded(target, radius), egui::Stroke::new(c.guide_stroke, accent), c.dash_length, c.dash_gap));
    }
    painter.rect_stroke(live, radius, egui::Stroke::new(c.guide_stroke, accent), egui::StrokeKind::Outside);
    painter.add(corner_mark(kit, live, true));
}

pub const GRID_REVEAL: &str = "grid reveal";
pub fn over_edit_overlay(ctx: &egui::Context, at: egui::Pos2) -> bool {
    ctx.layer_id_at(at) == Some(egui::LayerId::new(Order::Middle, app_base::chrome_host::edit_overlay_id()))
}
const REVEAL: &str = "catalogue reveal";

#[derive(Clone, Copy, Debug)]
struct Reveal {
    placement: PlacementId,
    since: Option<f64>,
}

pub fn reveal(ctx: &egui::Context, placement: PlacementId) {
    ctx.data_mut(|data| data.insert_temp(Id::new(REVEAL), Reveal { placement, since: None }));
    ctx.request_repaint();
}

fn revealing(ui: &Ui, kit: &Kit, grid: &Grid, drawn: &[(PlacementId, egui::Rect)]) -> Option<PlacementId> {
    let c = &kit.c;
    let mut held = ui.data(|data| data.get_temp::<Reveal>(Id::new(REVEAL)))?;
    let Some((_, rect)) = drawn.iter().find(|(id, _)| *id == held.placement) else {
        ui.data_mut(|data| data.remove::<Reveal>(Id::new(REVEAL)));
        return None;
    };
    let now = ui.input(|input| input.time);
    if held.since.is_none() {
        let within = rect.translate(-grid.content_origin().to_vec2()).expand2(Vec2::new(0.0, c.catalogue_inset));
        ui.data_mut(|data| data.insert_temp(Id::new(GRID_REVEAL), within));
        held.since = Some(now);
    }
    if held.since.is_some_and(|since| now - since >= std::time::Duration::from_millis(u64::from(c.catalogue_reveal_ms)).as_secs_f64()) {
        ui.data_mut(|data| data.remove::<Reveal>(Id::new(REVEAL)));
        ui.ctx().request_repaint();
        return None;
    }
    ui.data_mut(|data| data.insert_temp(Id::new(REVEAL), held));
    ui.ctx().request_repaint();
    Some(held.placement)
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

#[expect(clippy::too_many_arguments, reason = "overlay pass gathers each frame-owned overlay input without allocating a wrapper")]
pub fn overlays(ctx: &egui::Context, kit: &Kit, app: &App, spots: &[Spot], grid: egui::Rect, cells: Option<&Grid>, offer: &crate::add_widgets::Offer<'_>, chooser: &CountryChooser<'_>, icon_menu: Option<&crate::popovers::IconMenu>, acts: &mut Vec<Act>) {
    if let Some((_, panel)) = editing(app) {
        let picking = matches!(panel, Panel::Picker { .. });
        if *panel == Panel::Closed && !app.input().typing() && !kit_ui::any_popover_except(ctx, Some(Id::new(crate::popovers::UNDO_TOAST))) && icon_menu.is_none()
            && !matches!(app.frames(), app_state::frame::Frames::Open { .. })
            && app.pages().task() == &app_state::pages::PageTask::Idle
            && !ctx.input(|input| input.pointer.any_down())
        {
            ctx.input_mut(|input| {
                let ctrl = egui::Modifiers::CTRL;
                if input.consume_key(ctrl | egui::Modifiers::SHIFT, egui::Key::Z) || input.consume_key(ctrl, egui::Key::Y) {
                    acts.push(pages(PagesEvent::Redo));
                } else if input.consume_key(ctrl, egui::Key::Z) {
                    acts.push(pages(PagesEvent::Undo));
                }
            });
        }
        egui::Area::new(app_base::chrome_host::edit_overlay_id()).enabled(!picking).order(Order::Middle).fixed_pos(grid.min).constrain(false).show(ctx, |ui| {
            ui.set_clip_rect(grid);
            ui.set_min_size(grid.size());
            if !picking && let Some(cells) = cells {
                edit_spot(ui, kit, app, spots, *cells, acts);
            }
        });
        crate::popovers::panel_overlays(ctx, kit, app, panel, offer, acts);
    }
    crate::popovers::page_task_overlay(ctx, kit, app, acts);
    crate::popovers::frame_overlay(ctx, kit, app, spots, chooser, icon_menu, acts);
}
