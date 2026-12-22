use app_state::export::{Arrange, Board, CameraMode, Edges, ExportEvent, Gesture, Job, Laid, MAP_TILE, Placed, Preview, STEP_SHARE, Sheet};
use app_state::keys::{Action, Keymap};
use app_state::layout::{PlacementId, Rect};
use egui::{Id, Pos2, Sense, Vec2, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use taffy::prelude::*;

use super::brush::Brush;
use super::{Form, camera, export, timeline};
use crate::chrome::Act;
use crate::components::{Availability, Kind as ButtonKind, Kit, MenuItem, PopoverAlign, Size as ButtonSize, Status, StatusTone};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};
use crate::menu::{Kind, Look};

pub const PREVIEW: &str = "Preview";
pub const PREVIEW_UNAVAILABLE: &str = "Preview Unavailable";
pub const PREPARING: &str = "Preparing The Preview";
pub const RESET_FRAMING: &str = "Reset Framing";
pub const ARRANGE: &str = "Arrange";
pub const FILL_FRAME: &str = "Fill The Frame";
pub const WHOLE_PAGE: &str = "Whole Page";
pub const BESIDE_MAP: &str = "Beside The Map";
pub const IN_CORNERS: &str = "In The Corners";
pub const BY_HAND: &str = "By Hand";
pub const UNDO: &str = "Undo";
pub const REDO: &str = "Redo";
pub const RETRY: &str = "Try Again";
const HELD: &str = "export tile held";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Canvas {
    frame: egui::Rect,
    scale: f32,
}

impl Canvas {
    fn new(frame: egui::Rect, width: u32) -> Self {
        Canvas { frame, scale: frame.width() / width.max(1) as f32 }
    }

    fn screen(self, rect: Rect) -> egui::Rect {
        egui::Rect::from_min_size(self.frame.min + Vec2::new(rect.x, rect.y) * self.scale, Vec2::new(rect.w, rect.h) * self.scale)
    }

    fn pixel(self, at: Pos2) -> [f32; 2] {
        let by = (at - self.frame.min) / self.scale.max(f32::MIN_POSITIVE);
        [by.x, by.y]
    }

    fn share(self, by: Vec2) -> [f32; 2] {
        let size = self.frame.size();
        [by.x / size.x.max(1.0), by.y / size.y.max(1.0)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Move,
    Resize(Edges),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    id: PlacementId,
    grab: Grab,
    from: Pos2,
}

pub(super) struct Scene {
    layer: egui::LayerId,
    canvas: Canvas,
    lift: Option<Lift>,
    editing: bool,
    bare: bool,
}

struct Lift {
    board: Option<Board>,
    onto: Option<PlacementId>,
    by: Vec2,
}

pub(super) fn tile_id(id: PlacementId) -> Id {
    Id::new(("export tile", id.0))
}

pub(super) fn tile_title(f: &Form<'_>, id: PlacementId) -> String {
    if id == MAP_TILE && f.job.map() {
        return app_base::catalogue::MAP_TITLE.to_owned();
    }
    f.job.framed.board.tile(id).map_or_else(String::new, |tile| f.app.pages().title(&tile.placement).into_owned())
}

pub(super) fn with_sheet<R>(f: &Form<'_>, read: impl FnOnce(&Sheet<'_>) -> R) -> R {
    app_base::export_meta::with_sheet(f.theme, f.app.pages().catalogue(), f.job, read)
}

fn board(next: Board) -> Act {
    export(ExportEvent::Board(Box::new(next)))
}

fn fit(room: Vec2, size: [u32; 2]) -> Vec2 {
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    let width = room.x.min(room.y * aspect).max(1.0);
    Vec2::new(width.floor(), (width / aspect).floor())
}

pub(super) fn pane(m: &mut Menu<'_>, f: &Form<'_>, preview: Option<&Preview>, room: Vec2, acts: &mut Vec<Act>) -> Scene {
    let c = m.kit.c;
    let job = f.job;
    let gap = c.popover_gap;
    let pane = Style { padding: build::pad(c.export_preview_pad, c.export_preview_pad), align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, ..build::grow(build::column(gap)) };
    let at = m.add(pane, Kind::Fill { role: c.overlay_ground, radius: 0.0, opacity: 1.0 });
    m.inside(at, |m| {
        let size = fit(room - Vec2::new(0.0, c.line_height + gap + c.export_bar_height + gap), job.size());
        let scene = frame(m, f, preview, size, acts);
        timeline::timeline(m, f, room.x, matches!(preview, Some(Preview::Shown)), acts);
        bar(m, f, preview, room.x, acts);
        scene
    })
}

fn pictured(f: &Form<'_>) -> Option<app_base::ui_types::ExportPreview> {
    let [width, height] = f.job.size().map(i64::from);
    f.shown.preview.filter(|drawn| {
        let [across, down] = drawn.size.map(i64::from);
        (across * height - down * width).abs() <= across.max(width)
    })
}

fn frame(m: &mut Menu<'_>, f: &Form<'_>, preview: Option<&Preview>, size: Vec2, acts: &mut Vec<Act>) -> Scene {
    let job = f.job;
    let image = pictured(f);
    let editing = preview.is_some();
    let needed = camera::needed(&job.framed.camera).filter(|_| job.map());
    let mut lift = None;
    let (response, ()) = m.hit(Id::new("export preview frame"), Look::Bare, Sense::hover(), Style { position: Position::Relative, ..build::fixed(size.x, size.y) }, |m, response| {
        if image.is_none() || needed.is_some() {
            m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..Default::default() }, Kind::Hatch { radius: 0.0 });
        }
        if editing {
            let canvas = Canvas::new(response.rect, job.config.width);
            lift = tiles(m, f, canvas, acts);
            reset(m, f, canvas, acts);
        }
        if let Some(needed) = &needed {
            ask(m, needed.title, needed.action, |m| camera::open_selector(&m.ctx(), needed));
        } else if image.is_none() && matches!(preview, Some(Preview::Stale | Preview::Rendering(_))) {
            centred(m, |m| {
                let c = m.kit.c;
                m.boxed(Style { align_items: AlignItems::CENTER, ..build::row(c.popover_gap) }, |m| {
                    spinner(m);
                    m.text(PREPARING, TypeRole::BodyStrong, c.overlay_ink);
                });
            });
        } else if let Some(Preview::Failed(why)) = preview {
            let shown = chrome_controls::status::failure(PREVIEW_UNAVAILABLE, RETRY, why);
            let c = m.kit.c;
            centred(m, |m| {
                m.boxed(Style { size: Size { width: length(c.picker_height), height: auto() }, ..build::column(0.0) }, |m| {
                    let press = m.status(Id::new("export preview failed"), &shown);
                    acts.extend(crate::components::status_act(press, &shown, || Some(export(ExportEvent::Preview))));
                });
            });
        }
    });
    let title = f.crumbs.join(" ");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, PREVIEW));
    m.ctx().accesskit_node_builder(response.id, |node| node.set_description(format!("{title} · {}", caption(f))));
    Scene { layer: m.ui.layer_id(), canvas: Canvas::new(response.rect, job.config.width), lift, editing, bare: image.is_none() || needed.is_some() }
}

pub(super) fn spinner(m: &mut Menu<'_>) {
    let side = m.kit.c.menu_icon_size;
    m.add(build::fixed(side, side), Kind::Spinner { reduced: m.kit.reduced });
    if !m.kit.reduced {
        m.ctx().request_repaint();
    }
}

fn centred(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>)) {
    let whole = Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..build::centred(build::column(0.0)) };
    m.boxed(whole, |m| {
        let c = m.kit.c;
        let plate = m.add(Style { padding: build::pad(c.popover_gap, c.popover_gap), ..build::column(0.0) }, Kind::Plate { fill: Some((c.overlay_ground, 1.0)), line: Some((c.overlay_edge, 1.0)), width: c.control_stroke, radius: m.kit.tokens.radius.get(c.overlay_radius) });
        m.inside(plate, add);
    });
}

fn ask(m: &mut Menu<'_>, title: &str, action: &str, act: impl FnOnce(&mut Menu<'_>)) {
    centred(m, |m| {
        let c = m.kit.c;
        m.boxed(Style { align_items: AlignItems::CENTER, ..build::column(c.popover_gap) }, |m| {
            m.boxed(build::row(c.menu_item_gap), |m| {
                m.icon(Icon::Alert, m.kit.menu.icon, c.warning_mark, false);
                m.text(title, TypeRole::BodyStrong, c.overlay_ink);
            });
            if m.button_as(Id::new("export needs"), ButtonKind::Primary, ButtonSize::Small, None, action, true).clicked() {
                act(m);
            }
        });
    });
}

fn tiles(m: &mut Menu<'_>, f: &Form<'_>, canvas: Canvas, acts: &mut Vec<Act>) -> Option<Lift> {
    let ctx = m.ctx();
    let selected = f.app.export().selected();
    if let Some(rect) = f.laid.map {
        let response = m.ui.interact(canvas.screen(rect), tile_id(MAP_TILE), Sense::click_and_drag());
        named(f, &response, MAP_TILE, selected);
        if response.clicked() {
            acts.push(export(ExportEvent::Select(Some(MAP_TILE))));
        }
        gestures(m, (f.job, f.app.keymap()), rect, canvas, &response, acts);
    }
    for (id, rect) in &f.laid.widgets {
        let response = m.ui.interact(canvas.screen(*rect), tile_id(*id), Sense::click_and_drag());
        named(f, &response, *id, selected);
        if response.clicked() || response.drag_started() {
            response.request_focus();
            if selected != Some(*id) {
                acts.push(export(ExportEvent::Select(Some(*id))));
            }
        }
        if response.drag_started()
            && let Some(from) = ctx.input(|input| input.pointer.press_origin())
        {
            ctx.data_mut(|data| data.insert_temp(Id::new(HELD), Held { id: *id, grab: Grab::Move, from }));
        }
        if response.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        if response.has_focus() {
            keyed(m, f, *id, &response, acts);
        }
    }
    if let Some((id, rect)) = selected.filter(|id| f.resizable(*id)).and_then(|id| f.laid.rect(id).map(|rect| (id, rect))) {
        handles(m, id, canvas.screen(rect));
    }
    lifted(&ctx, f, canvas, acts)
}

fn named(f: &Form<'_>, response: &egui::Response, id: PlacementId, selected: Option<PlacementId>) {
    let title = tile_title(f, id);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, &title);
        info.selected = Some(selected == Some(id));
        info
    });
}

fn sides() -> [Edges; 8] {
    let none = Edges::default();
    [
        Edges { left: true, ..none },
        Edges { right: true, ..none },
        Edges { top: true, ..none },
        Edges { bottom: true, ..none },
        Edges { left: true, top: true, ..none },
        Edges { right: true, top: true, ..none },
        Edges { left: true, bottom: true, ..none },
        Edges { right: true, bottom: true, ..none },
    ]
}

fn handle(rect: egui::Rect, edges: Edges, reach: f32) -> egui::Rect {
    let half = f32::midpoint(reach, 0.0);
    let span = |before: bool, after: bool, low: f32, high: f32| match (before, after) {
        (true, _) => (low - half, low + half),
        (_, true) => (high - half, high + half),
        _ => (low + half, high - half),
    };
    let (left, right) = span(edges.left, edges.right, rect.left(), rect.right());
    let (top, bottom) = span(edges.top, edges.bottom, rect.top(), rect.bottom());
    egui::Rect::from_min_max(Pos2::new(left, top), Pos2::new(right.max(left), bottom.max(top)))
}

fn cursor(edges: Edges) -> egui::CursorIcon {
    match (edges.left || edges.right, edges.top || edges.bottom) {
        (true, false) => egui::CursorIcon::ResizeHorizontal,
        (false, true) => egui::CursorIcon::ResizeVertical,
        _ if edges.left == edges.top => egui::CursorIcon::ResizeNwSe,
        _ => egui::CursorIcon::ResizeNeSw,
    }
}

fn handles(m: &mut Menu<'_>, id: PlacementId, rect: egui::Rect) {
    let ctx = m.ctx();
    let reach = m.kit.c.export_handle_hit;
    for (at, edges) in sides().into_iter().enumerate() {
        let response = m.ui.interact(handle(rect, edges, reach), tile_id(id).with(("edge", at)), Sense::click_and_drag());
        if response.hovered() || response.dragged() {
            ctx.set_cursor_icon(cursor(edges));
        }
        if response.drag_started()
            && let Some(from) = ctx.input(|input| input.pointer.press_origin())
        {
            ctx.data_mut(|data| data.insert_temp(Id::new(HELD), Held { id, grab: Grab::Resize(edges), from }));
        }
    }
}

fn lifted(ctx: &egui::Context, f: &Form<'_>, canvas: Canvas, acts: &mut Vec<Act>) -> Option<Lift> {
    let key = Id::new(HELD);
    let held: Held = ctx.data(|data| data.get_temp(key))?;
    let (pointer, down, escaped) = ctx.input(|input| (input.pointer.latest_pos(), input.pointer.any_down(), input.key_pressed(egui::Key::Escape)));
    if escaped || pointer.is_none() || f.laid.rect(held.id).is_none() {
        ctx.data_mut(|data| data.remove::<Held>(key));
        return None;
    }
    let pointer = pointer?;
    let by = pointer - held.from;
    let held_board = &f.job.framed.board;
    let at = f.job.at();
    let lift = with_sheet(f, |sheet| match held.grab {
        Grab::Resize(edges) => Lift { board: Some(held_board.resized(at, sheet, held.id, edges, canvas.share(by))), onto: None, by: Vec2::ZERO },
        Grab::Move => {
            let onto = f.laid.over(canvas.pixel(pointer)).filter(|id| *id != held.id && *id != MAP_TILE);
            let board = match onto {
                Some(onto) => Some(held_board.swapped(at, sheet, held.id, onto)),
                None if f.job.map() => {
                    let stage = held_board.stage(f.job.size(), sheet);
                    f.laid.rect(held.id).map(|rect| {
                        let to = held_board.snapped(f.job.config.shape, f.job.size(), held.id, stage.placed(rect).moved(canvas.share(by)));
                        held_board.put(at, sheet, held.id, to)
                    })
                }
                None => None,
            };
            Lift { board, onto, by }
        }
    });
    ctx.set_cursor_icon(match held.grab {
        Grab::Move => egui::CursorIcon::Grabbing,
        Grab::Resize(edges) => cursor(edges),
    });
    if down {
        ctx.request_repaint();
        return Some(lift);
    }
    ctx.data_mut(|data| data.remove::<Held>(key));
    if let Some(next) = lift.board.filter(|next| next != &**held_board) {
        acts.push(board(next));
    }
    None
}

fn toward(laid: &Laid, id: PlacementId, across: f32, down: f32) -> Option<PlacementId> {
    let centre = |rect: &Rect| Pos2::new(rect.x + f32::midpoint(rect.w, 0.0), rect.y + f32::midpoint(rect.h, 0.0));
    let from = centre(&laid.rect(id)?);
    let ahead = |to: Pos2| {
        let by = to - from;
        let along = by.x * across + by.y * down;
        let aside = (by.x * down).abs() + (by.y * across).abs();
        (along > aside).then_some(along + aside)
    };
    laid.widgets.iter().filter(|(held, _)| *held != id).filter_map(|(held, rect)| ahead(centre(rect)).map(|far| (*held, far))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(held, _)| held)
}

fn keyed(m: &Menu<'_>, f: &Form<'_>, id: PlacementId, response: &egui::Response, acts: &mut Vec<Act>) {
    let ctx = m.ctx();
    ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    let pressed = super::pressed(&ctx);
    let remove = pressed.iter().any(|(key, _)| matches!(key, egui::Key::Delete | egui::Key::Backspace));
    let shift = pressed.iter().any(|(_, shift)| *shift);
    let arrows = pressed.iter().fold([0.0_f32; 2], |[across, down], (key, _)| match key {
        egui::Key::ArrowRight => [across + 1.0, down],
        egui::Key::ArrowLeft => [across - 1.0, down],
        egui::Key::ArrowDown => [across, down + 1.0],
        egui::Key::ArrowUp => [across, down - 1.0],
        _ => [across, down],
    });
    let held = &f.job.framed.board;
    if remove {
        acts.push(board(held.without(f.job.size(), id)));
        return;
    }
    if arrows == [0.0, 0.0] {
        return;
    }
    let at = f.job.at();
    let step = arrows.map(|way| way * STEP_SHARE);
    let next = with_sheet(f, |sheet| {
        if shift {
            let edges = Edges { right: arrows[0] != 0.0, bottom: arrows[1] != 0.0, ..Edges::default() };
            return Some(held.resized(at, sheet, id, edges, step));
        }
        if let Some(onto) = toward(&f.laid, id, arrows[0], arrows[1]).filter(|_| !f.job.map()) {
            return Some(held.swapped(at, sheet, id, onto));
        }
        let rect = f.laid.rect(id).filter(|_| f.job.map())?;
        let placed: Placed = held.stage(f.job.size(), sheet).placed(rect);
        Some(held.put(at, sheet, id, placed.moved(step)))
    });
    acts.extend(next.filter(|next| next != &**held).map(board));
}

fn reset_id() -> Id {
    Id::new("export reset framing")
}

fn reset_place(kit: &Kit, f: &Form<'_>, canvas: Canvas) -> Option<egui::Rect> {
    let map = canvas.screen(f.laid.map.filter(|_| f.job.framing_changed())?);
    let (side, inset) = (kit.icon_button().hit, kit.c.export_tile_pad);
    Some(egui::Rect::from_min_size(map.min + Vec2::splat(inset), Vec2::splat(side)))
}

fn reset(m: &Menu<'_>, f: &Form<'_>, canvas: Canvas, acts: &mut Vec<Act>) {
    let Some(rect) = reset_place(&m.kit, f, canvas).filter(|_| m.ctx().data(|data| data.get_temp::<Held>(Id::new(HELD))).is_none()) else { return };
    let response = m.ui.interact(rect, reset_id(), Sense::click());
    chrome_controls::access::button(&response, RESET_FRAMING, Availability::Open);
    if crate::components::on_hover_tooltip(response, &m.kit, RESET_FRAMING, false).clicked() {
        acts.push(export(ExportEvent::ResetFraming));
    }
}

pub(super) fn paint(ctx: &egui::Context, kit: &Kit, f: &Form<'_>, scene: &Scene) {
    let c = &kit.c;
    let canvas = scene.canvas;
    let brush = Brush::new(ctx, kit, scene.layer, canvas.frame.expand(c.export_handle_size));
    let whole = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let square = egui::CornerRadius::ZERO;
    let image = pictured(f).filter(|_| !scene.bare);
    if let Some(image) = image {
        let dimmed = if scene.lift.is_some() { c.export_dim_opacity } else if f.relaid { c.export_ghost_opacity } else { 1.0 };
        brush.picture(image.texture, canvas.frame, whole, egui::Color32::WHITE.gamma_multiply(dimmed));
    }
    brush.outline(canvas.frame, square, egui::Stroke::new(c.control_stroke, kit.ink(c.overlay_edge)), egui::StrokeKind::Outside);
    if !scene.editing {
        return;
    }
    let accent = kit.ink(c.guide_line);
    let thin = egui::Stroke::new(c.control_stroke, accent);
    let thick = egui::Stroke::new(c.export_outline_stroke, accent);
    let outline = |rect: egui::Rect, stroke: egui::Stroke| brush.outline(rect, square, stroke, egui::StrokeKind::Inside);
    let selected = f.app.export().selected();
    if let Some(lift) = &scene.lift {
        lifting(&brush, kit, f, canvas, lift, image);
        return;
    }
    let pointed = ctx.data(|data| data.get_temp::<PlacementId>(pointed_key()));
    let focused = ctx.memory(|memory| memory.focused());
    let hovered = ctx.pointer_latest_pos().filter(|at| canvas.frame.contains(*at) && ctx.layer_id_at(*at) == Some(scene.layer)).and_then(|at| f.laid.over(canvas.pixel(at)));
    let every = f.laid.map.map(|rect| (MAP_TILE, rect)).into_iter().chain(f.laid.widgets.iter().copied());
    for (id, rect) in every {
        let rect = canvas.screen(rect);
        if selected == Some(id) {
            outline(rect, thick);
            for edges in sides().into_iter().filter(|_| f.resizable(id)) {
                let side = c.export_handle_size;
                let knob = egui::Rect::from_center_size(handle(rect, edges, side).center(), Vec2::splat(side));
                brush.fill(knob, kit.radius(c.round_radius), accent);
            }
        } else if pointed == Some(id) || hovered == Some(id) || focused == Some(tile_id(id)) {
            outline(rect, thin);
        }
    }
    if let Some(rect) = reset_place(kit, f, canvas) {
        let lit = ctx.read_response(reset_id()).is_some_and(|response| response.hovered() || response.has_focus());
        let radius = kit.radius(c.control_radius);
        brush.fill(rect, radius, kit.ink(c.overlay_ground));
        brush.outline(rect, radius, egui::Stroke::new(c.control_stroke, kit.ink(if lit { c.guide_line } else { c.overlay_edge })), egui::StrokeKind::Inside);
        brush.icon(egui::Rect::from_center_size(rect.center(), Vec2::splat(kit.icon_button().glyph)), Icon::Undo, kit.ink(c.overlay_ink));
    }
}

fn lifting(brush: &Brush, kit: &Kit, f: &Form<'_>, canvas: Canvas, lift: &Lift, image: Option<app_base::ui_types::ExportPreview>) {
    let c = &kit.c;
    let accent = kit.ink(c.guide_line);
    let square = egui::CornerRadius::ZERO;
    let (thin, thick) = (egui::Stroke::new(c.control_stroke, accent), egui::Stroke::new(c.export_outline_stroke, accent));
    let live = lift.board.as_ref().map(|board| {
        let mut job = f.job.clone();
        *job.framed.board = board.clone();
        app_base::export_meta::laid(f.theme, f.app.pages().catalogue(), &job)
    });
    let laid = live.as_ref().unwrap_or(&f.laid);
    let selected = f.app.export().selected();
    for (id, rect) in laid.map.map(|rect| (MAP_TILE, rect)).into_iter().chain(laid.widgets.iter().copied()) {
        brush.outline(canvas.screen(rect), square, if selected == Some(id) { thick } else { thin }, egui::StrokeKind::Inside);
    }
    if let Some(rect) = lift.onto.and_then(|onto| f.laid.rect(onto)) {
        brush.fill(canvas.screen(rect), square, kit.faded(c.guide_line, c.export_band_opacity));
    }
    if let (Some(rect), Some(image)) = (selected.and_then(|id| f.laid.rect(id)).filter(|_| lift.by != Vec2::ZERO), image) {
        let from = canvas.screen(rect);
        let uv = |at: Pos2| ((at - canvas.frame.min) / canvas.frame.size()).to_pos2();
        brush.picture(image.texture, from.translate(lift.by), egui::Rect::from_min_max(uv(from.min), uv(from.max)), egui::Color32::WHITE.gamma_multiply(c.export_ghost_opacity));
        brush.outline(from.translate(lift.by), square, thick, egui::StrokeKind::Inside);
    }
}

pub(super) fn still(m: &mut Menu<'_>, f: &Form<'_>, room: Vec2) -> Scene {
    let c = m.kit.c;
    let size = fit(room, f.job.size());
    let pane = Style { padding: build::pad(c.export_preview_pad, c.export_preview_pad), ..build::centred(build::grow(build::column(0.0))) };
    let at = m.add(pane, Kind::Fill { role: c.overlay_ground, radius: 0.0, opacity: 1.0 });
    m.inside(at, |m| frame(m, f, None, size, &mut Vec::new()))
}

pub(super) fn pointed_key() -> Id {
    Id::new("export tile pointed")
}

fn caption(f: &Form<'_>) -> String {
    format!("{} × {} · {}", f.job.config.width, f.job.config.height, widget_core::date::format_date_time(f.shown_hour()))
}

fn bar(m: &mut Menu<'_>, f: &Form<'_>, preview: Option<&Preview>, width: f32, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    m.boxed(Style { size: Size { width: length(width), height: length(c.export_bar_height) }, align_items: AlignItems::CENTER, ..build::row(c.menu_item_gap + c.menu_item_gap) }, |m| {
        if preview.is_some() {
            super::adding::button(m, f, acts);
            arrange(m, f, acts);
            let open = |able: bool| if able { Availability::Open } else { Availability::Held("") };
            if m.icon_button(Id::new("export undo"), Icon::Undo, UNDO, false, open(f.app.export().can_undo())).clicked() {
                acts.push(export(ExportEvent::Undo));
            }
            if m.icon_button(Id::new("export redo"), Icon::Redo, REDO, false, open(f.app.export().can_redo())).clicked() {
                acts.push(export(ExportEvent::Redo));
            }
        }
        m.filler();
        if matches!(preview, Some(Preview::Stale | Preview::Rendering(_))) {
            spinner(m);
        }
        if width > c.export_result_width + c.export_date_width {
            m.text(&caption(f), TypeRole::Label, c.overlay_quiet_ink);
        }
    });
}

fn arrange(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let held = &f.job.framed.board;
    let options: &[(Arrange, &str)] = if f.job.map() {
        &[(Arrange::Beside, BESIDE_MAP), (Arrange::Corners, IN_CORNERS)]
    } else if matches!(f.job.target, app_state::export::Target::Page(_)) {
        &[(Arrange::Grid, FILL_FRAME), (Arrange::Page, WHOLE_PAGE)]
    } else {
        &[(Arrange::Grid, FILL_FRAME)]
    };
    let shape = f.job.config.shape;
    let by_hand = held.hand.contains_key(&shape);
    if f.laid.widgets.len() < usize::from(!f.job.map()) + 1 && !by_hand && held.arrange != Arrange::Page {
        return;
    }
    let shown = if by_hand { BY_HAND } else { options.iter().find(|(arrange, _)| *arrange == held.arrange).map_or(BY_HAND, |(_, label)| label) };
    super::chip(m, Id::new("export arrange"), shown, ARRANGE, PopoverAlign::Start, |pm, close| {
        for (arrange, label) in options {
            let checked = !by_hand && held.arrange == *arrange;
            if pm.item(&MenuItem::new(label).checked(checked).reserve_icon_slot(false)).clicked() {
                if !checked {
                    acts.push(board(held.arranged(shape, *arrange)));
                }
                close();
            }
        }
    });
}

fn gestures(m: &Menu<'_>, (job, keymap): (&Job, &Keymap), map: Rect, canvas: Canvas, response: &egui::Response, acts: &mut Vec<Act>) {
    let ctx = m.ctx();
    let from = match job.framed.camera.mode {
        CameraMode::Scripted => camera::framing_place(job),
        CameraMode::Fixed | CameraMode::Follow => job.framed.place,
    };
    let Some(from) = from else { return };
    if response.double_clicked() {
        acts.push(export(ExportEvent::ResetFraming));
        return;
    }
    let local = |at: Pos2| {
        let [x, y] = canvas.pixel(at);
        [x - map.x, y - map.y]
    };
    let region = [map.w.round().max(1.0) as u32, map.h.round().max(1.0) as u32];
    let reframe = |drag, notches, at| export(ExportEvent::Reframe(Gesture { from, drag, notches, at, frame: region }));
    if let Some(pointer) = response.hover_pos() {
        let lines = ctx.input(|input| {
            input.raw.events.iter().map(|event| match event {
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => delta.y,
                egui::Event::MouseWheel { delta, .. } => delta.y / app_state::export::WHEEL_PIXELS_PER_LINE,
                _ => 0.0,
            }).sum::<f32>()
        });
        let key = Id::new("export wheel lines");
        let held = ctx.data(|data| data.get_temp::<f32>(key)).unwrap_or(0.0) + lines;
        let notches = held.trunc() as i32;
        ctx.data_mut(|data| data.insert_temp(key, held - held.trunc()));
        if notches != 0 {
            acts.push(reframe(None, notches, local(pointer)));
        }
    }
    let centre = [f32::midpoint(region[0] as f32, 0.0), f32::midpoint(region[1] as f32, 0.0)];
    let pressed = |action: Action| i32::from(response.has_focus() && ctx.input(|input| input.events.iter().any(|event| app_base::input::pressed(event, keymap.chords(action)))));
    let step = pressed(Action::ZoomIn) - pressed(Action::ZoomOut);
    if step != 0 {
        acts.push(reframe(None, step, centre));
    }
    if job.framed.camera.mode == CameraMode::Follow {
        return;
    }
    let across = pressed(Action::PanLeft) - pressed(Action::PanRight);
    let down = pressed(Action::PanUp) - pressed(Action::PanDown);
    if across != 0 || down != 0 {
        let ratio = m.kit.c.export_pan_key_ratio;
        let to = [centre[0] + across as f32 * region[0] as f32 * ratio, centre[1] + down as f32 * region[1] as f32 * ratio];
        acts.push(reframe(Some((centre, to)), 0, to));
    }
    let key = Id::new("export pan start");
    if response.drag_started()
        && let Some(start) = ctx.input(|input| input.pointer.press_origin())
    {
        ctx.data_mut(|data| data.insert_temp(key, start));
    }
    if response.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if response.drag_stopped()
        && let (Some(start), Some(end)) = (ctx.data(|data| data.get_temp::<Pos2>(key)), response.interact_pointer_pos())
    {
        ctx.data_mut(|data| data.remove::<Pos2>(key));
        acts.push(reframe(Some((local(start), local(end))), 0, local(end)));
    }
}

pub(super) fn small_text(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let Some(shown) = app_base::export_meta::small_text(f.job, &f.laid) else { return };
    let percent = app_state::export::scale_percent(shown);
    let page = f.job.framed.board.arrange == Arrange::Page && !f.job.framed.board.hand.contains_key(&f.job.config.shape);
    let status = Status::new(StatusTone::Warning, super::SMALL_TEXT).quantity(&percent).reason(super::SMALL_TEXT_REASON);
    let status = if page { status.action(FILL_FRAME) } else { status };
    super::group(m, None, |m| {
        if m.status(Id::new("export small text"), &status) == Some(crate::components::Press::Action) {
            let mut next = f.job.framed.board.arranged(f.job.config.shape, Arrange::Grid);
            next.shown = None;
            acts.push(board(next));
        }
    });
}
