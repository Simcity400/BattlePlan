use std::sync::Arc;

use egui::{Id, Vec2};
use scene_style::RadiusRole;
use taffy::prelude::*;

use super::build::Menu;
use super::layout::{Bounds, Laid, Text};
use super::Sheet;
use crate::frame::motion::Tween;
use crate::components::{self as kit_ui, CloseReason, Kit, PopoverConfig, PopoverResponse, PopoverScope};

#[derive(Clone, Copy, Debug)]
struct Session {
    last_frame: u64,
    opening: Option<Opening>,
    opener: Option<Id>,
}

#[derive(Clone, Copy, Debug)]
struct Opening {
    size: Vec2,
    relative_anchor: egui::Rect,
}

#[derive(Clone, Debug, Default)]
struct Shown {
    pass: u64,
    sheets: Vec<Option<Sheet>>,
}

fn shown_id() -> Id {
    Id::new("menu sheets shown")
}

fn laid_id(id: Id) -> Id {
    id.with("menu laid")
}

fn reserve(ctx: &egui::Context) -> usize {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let shown = data.get_temp_mut_or_default::<Shown>(shown_id());
        if shown.pass != pass {
            *shown = Shown { pass, sheets: Vec::new() };
        }
        shown.sheets.push(None);
        shown.sheets.len() - 1
    })
}

#[derive(Clone)]
struct Fade {
    id: Id,
    opacity: Tween,
    frame: u64,
    sheet: Option<Sheet>,
}

fn fades_id() -> Id {
    Id::new("menu fades")
}

impl Fade {
    fn advance(&mut self, kit: &Kit, frame: u64, dt: f32, open: bool) {
        let motion = &kit.tokens.motion;
        let (goal, curve) = if open { (1.0, motion.overlay_in) } else { (0.0, motion.overlay_out) };
        if self.frame != frame && self.opacity.goal() == goal {
            self.opacity.step(dt);
        }
        self.opacity.aim(goal, curve, kit.reduced);
        self.frame = frame;
    }
}

pub(crate) fn opening(ctx: &egui::Context, kit: &Kit, id: Id) -> f32 {
    let frame = ctx.cumulative_frame_nr();
    let dt = ctx.input(|i| i.stable_dt);
    let opacity = ctx.data_mut(|data| {
        let fades = data.get_temp_mut_or_default::<Vec<Fade>>(fades_id());
        let fade = match fades.iter_mut().find(|fade| fade.id == id) {
            Some(fade) => fade,
            None => fades.push_mut(Fade { id, opacity: Tween::at(0.0), frame, sheet: None }),
        };
        fade.advance(kit, frame, dt, true);
        fade.opacity
    });
    if opacity.moving() {
        super::mark_moving(ctx);
    }
    opacity.value()
}

pub fn finish(ctx: &egui::Context, kit: &Kit) -> Vec<Sheet> {
    let pass = ctx.cumulative_pass_nr();
    let frame = ctx.cumulative_frame_nr();
    let dt = ctx.input(|i| i.stable_dt);
    let moving = ctx.data_mut(|data| {
        let mut fades = data.remove_temp::<Vec<Fade>>(fades_id()).unwrap_or_default();
        let shown = data.get_temp_mut_or_default::<Shown>(shown_id());
        if shown.pass != pass {
            shown.pass = pass;
            shown.sheets.clear();
        }
        let mut closing = Vec::new();
        fades.retain_mut(|fade| {
            if let Some(live) = shown.sheets.iter().flatten().find(|s| s.id == fade.id) {
                fade.sheet = Some(live.clone());
                return true;
            }
            fade.advance(kit, frame, dt, false);
            let Some(sheet) = &fade.sheet else { return false };
            if fade.opacity.value() <= 0.0 {
                return false;
            }
            closing.push(Some(Sheet { opacity: fade.opacity.value(), ..sheet.clone() }));
            true
        });
        let moving = !closing.is_empty();
        if moving {
            shown.sheets.splice(..0, closing);
        }
        if !fades.is_empty() {
            data.insert_temp(fades_id(), fades);
        }
        moving
    });
    if moving {
        super::mark_moving(ctx);
    }
    sheets(ctx)
}

fn fill(ctx: &egui::Context, at: usize, sheet: Sheet) {
    ctx.data_mut(|data| {
        let shown = data.get_temp_mut_or_default::<Shown>(shown_id());
        if let Some(slot) = shown.sheets.get_mut(at) {
            *slot = Some(sheet);
        }
    });
}

pub(crate) fn hover_backdrop(ctx: &egui::Context, kit: &Kit, response: &egui::Response) {
    let rect = response.rect;
    let id = response.layer_id.id;
    let mut laid = Laid::default();
    laid.size = (rect.width(), rect.height());
    laid.items.push(super::Placed { key: id, kind: super::Kind::Box, rect: scene_marks::Rect::new(0.0, 0.0, rect.width(), rect.height()), clip: None });
    let slot = reserve(ctx);
    fill(ctx, slot, Sheet {
        id,
        origin: (rect.min.x, rect.min.y),
        laid: Arc::new(laid),
        opacity: 1.0,
        radius: Some(kit.c.tooltip_radius),
        surface: scene_style::FloatingSurface::Hover,
        elevation: Some(kit.c.tooltip_elevation),
        scrim: None,
        layer: response.layer_id,
        page: false,
    });
}

pub(crate) fn clear_hover_backdrop(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|data| {
        if let Some(mut shown) = data.get_temp::<Shown>(shown_id()) {
            for slot in &mut shown.sheets {
                if slot.as_ref().is_some_and(|sheet| sheet.id == id) {
                    *slot = None;
                }
            }
            data.insert_temp(shown_id(), shown);
        }
    });
}

pub fn sheets(ctx: &egui::Context) -> Vec<Sheet> {
    let pass = ctx.cumulative_pass_nr();
    let mut out: Vec<Sheet> = ctx.data(|data| data.get_temp::<Shown>(shown_id())).filter(|shown| shown.pass.saturating_add(1) >= pass).map(|shown| shown.sheets.into_iter().flatten().collect()).unwrap_or_default();
    out.sort_by_key(|sheet| sheet.layer.order);
    out
}

pub(crate) fn uncovered(clip: egui::Rect, bounds: egui::Rect, cover: egui::Rect) -> egui::Rect {
    let shown = bounds.intersect(clip);
    if !shown.intersects(cover) {
        return clip;
    }
    let sides = [
        egui::Rect::from_min_max(clip.min, egui::pos2(clip.max.x.min(cover.min.x), clip.max.y)),
        egui::Rect::from_min_max(egui::pos2(clip.min.x.max(cover.max.x), clip.min.y), clip.max),
        egui::Rect::from_min_max(clip.min, egui::pos2(clip.max.x, clip.max.y.min(cover.min.y))),
        egui::Rect::from_min_max(egui::pos2(clip.min.x, clip.min.y.max(cover.max.y)), clip.max),
    ];
    sides.into_iter().filter(|side| side.is_positive()).max_by(|a, b| a.intersect(shown).area().total_cmp(&b.intersect(shown).area())).filter(|side| side.intersect(shown).is_positive()).unwrap_or(egui::Rect::NOTHING)
}

fn beside_corner(clip: egui::Rect, cover: egui::Rect, radius: f32) -> bool {
    if !clip.is_positive() {
        return false;
    }
    let inner = cover.shrink(radius);
    let aside = |low: f32, high: f32, from: f32, to: f32| if high <= from { Some(from) } else if low >= to { Some(to) } else { None };
    let across = aside(clip.left(), clip.right(), inner.left(), inner.right());
    let down = aside(clip.top(), clip.bottom(), inner.top(), inner.bottom());
    across.zip(down).is_some_and(|(x, y)| {
        let centre = egui::pos2(x, y);
        clip.clamp(centre).distance(centre) + 1.0 >= radius
    })
}

pub fn cover(ctx: &egui::Context, kit: &Kit, shown: &[Sheet], page_beneath: bool) {
    if shown.is_empty() {
        return;
    }
    let scrim = f32::from(kit.ink(kit.c.scrim_light_band).a()) / f32::from(u8::MAX);
    let mut layers = vec![egui::LayerId::background()];
    layers.extend(ctx.memory(|memory| memory.layer_ids().filter(|layer| *layer != egui::LayerId::background()).collect::<Vec<_>>()));
    ctx.graphics_mut(|graphics| {
        for (at, sheet) in shown.iter().enumerate() {
            if sheet.opacity <= 0.0 {
                continue;
            }
            let keep = 1.0 - scrim * sheet.opacity;
            let over = super::egui_rect(sheet.rect());
            let radius = sheet.radius.map_or(0.0, |role| kit.tokens.radius.get(role));
            let above: Vec<egui::LayerId> = shown[at..].iter().map(|later| later.layer).collect();
            for layer in layers.iter().filter(|layer| layer.order <= sheet.layer.order && !above.contains(layer)) {
                let Some(list) = graphics.get_mut(*layer) else { continue };
                let dim = sheet.scrim.is_some() && !(page_beneath && layer.order == egui::Order::Background);
                let clips: Vec<egui::Rect> = list.all_entries().map(|clipped| if beside_corner(clipped.clip_rect, over, radius) { clipped.clip_rect } else { uncovered(clipped.clip_rect, clipped.shape.visual_bounding_rect(), over) }).collect();
                for (index, clip) in clips.into_iter().enumerate() {
                    list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                        clipped.clip_rect = clip;
                        if dim {
                            darken(&mut clipped.shape, keep);
                        }
                    });
                }
            }
        }
    });
}

fn darkened(colour: egui::Color32, keep: f32) -> egui::Color32 {
    let [r, g, b, a] = colour.to_array();
    let scaled = |channel: u8| (f32::from(channel) * keep).round() as u8;
    egui::Color32::from_rgba_premultiplied(scaled(r), scaled(g), scaled(b), a)
}

fn darken(shape: &mut egui::Shape, keep: f32) {
    use egui::epaint::ColorMode;
    let dim = |colour: &mut egui::Color32| *colour = darkened(*colour, keep);
    let dim_mode = |mode: &mut ColorMode| {
        if let ColorMode::Solid(colour) = mode {
            *colour = darkened(*colour, keep);
        }
    };
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| darken(shape, keep)),
        egui::Shape::Circle(circle) => {
            dim(&mut circle.fill);
            dim(&mut circle.stroke.color);
        }
        egui::Shape::Ellipse(ellipse) => {
            dim(&mut ellipse.fill);
            dim(&mut ellipse.stroke.color);
        }
        egui::Shape::LineSegment { stroke, .. } => dim(&mut stroke.color),
        egui::Shape::Path(path) => {
            dim(&mut path.fill);
            dim_mode(&mut path.stroke.color);
        }
        egui::Shape::Rect(rect) => {
            dim(&mut rect.fill);
            dim(&mut rect.stroke.color);
        }
        egui::Shape::Text(text) => text.opacity_factor *= keep,
        egui::Shape::Mesh(mesh) => std::sync::Arc::make_mut(mesh).vertices.iter_mut().for_each(|vertex| dim(&mut vertex.color)),
        egui::Shape::QuadraticBezier(curve) => {
            dim(&mut curve.fill);
            dim_mode(&mut curve.stroke.color);
        }
        egui::Shape::CubicBezier(curve) => {
            dim(&mut curve.fill);
            dim_mode(&mut curve.stroke.color);
        }
        egui::Shape::Noop | egui::Shape::Callback(_) => {}
    }
}

fn spot_id() -> Id {
    Id::new("menu spotlight")
}

pub fn spot(ctx: &egui::Context, overlay: crate::spotlight::Overlay) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(spot_id(), (pass, overlay)));
}

pub fn spotted(ctx: &egui::Context) -> crate::spotlight::Overlay {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<(u64, crate::spotlight::Overlay)>(spot_id())).filter(|(at, _)| at.saturating_add(1) >= pass).map(|(_, overlay)| overlay).unwrap_or_default()
}

pub(crate) fn last_laid(ctx: &egui::Context, id: Id) -> Option<Arc<Laid>> {
    ctx.data(|data| data.get_temp::<Arc<Laid>>(laid_id(id)))
}

fn wheel(ctx: &egui::Context, prev: &Laid, origin: egui::Pos2, layer: egui::LayerId, row: f32) {
    let Some(at) = ctx.pointer_hover_pos() else { return };
    let (smooth, direct) = ctx.input(|input| kit_ui::wheel_split(input, row, prev.size.1));
    let sideways = smooth.x + direct.x;
    let delta = smooth.y + direct.y;
    if (delta.abs() <= f32::EPSILON && sideways.abs() <= f32::EPSILON) || ctx.layer_id_at(at) != Some(layer) {
        return;
    }
    let point = scene_marks::Point::new(at.x - origin.x, at.y - origin.y);
    let inside = |id| prev.shown(id).is_some_and(|view| view.contains(point));
    let across = prev.scrolls.iter().rev().find(|s| inside(s.id) && s.across > s.view.width());
    if let (Some(scrolled), true) = (across, sideways.abs() > f32::EPSILON) {
        let most = (scrolled.across - scrolled.view.width()).max(0.0);
        let id = super::layout::across_id(scrolled.id);
        if smooth.x.abs() > f32::EPSILON {
            super::build::add_smooth_offset(ctx, id, -smooth.x, most);
        }
        if direct.x.abs() > f32::EPSILON {
            super::build::add_direct_offset(ctx, id, -direct.x, most);
        }
        ctx.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
        ctx.request_repaint();
        return;
    }
    if delta.abs() <= f32::EPSILON {
        return;
    }
    let target = prev.scrolls.iter().rev().find(|s| {
        let at_target = super::build::target_offset_of(ctx, s.id);
        inside(s.id) && if delta > 0.0 { at_target > 0.0 || s.offset > 0.0 } else { at_target < s.content - s.view.height() || s.offset < s.content - s.view.height() }
    });
    if let Some(scrolled) = target {
        let most = (scrolled.content - scrolled.view.height()).max(0.0);
        if smooth.y.abs() > f32::EPSILON {
            super::build::add_smooth_offset(ctx, scrolled.id, -smooth.y, most);
        }
        if direct.y.abs() > f32::EPSILON {
            super::build::add_direct_offset(ctx, scrolled.id, -direct.y, most);
        }
        ctx.input_mut(|input| input.smooth_scroll_delta.y = 0.0);
        ctx.request_repaint();
    }
}

fn tick_scrolls(ctx: &egui::Context, prev: &Laid, reduced: bool) {
    let dt = ctx.input(|input| input.stable_dt);
    let eps = scene_style::scroll_eps(ctx.pixels_per_point());
    let mut active = false;
    for s in &prev.scrolls {
        let max_y = (s.content - s.view.height()).max(0.0);
        active |= super::build::tick_offset(ctx, s.id, dt, max_y, reduced, eps);
        let max_x = (s.across - s.view.width()).max(0.0);
        active |= super::build::tick_offset(ctx, super::layout::across_id(s.id), dt, max_x, reduced, eps);
    }
    if active {
        ctx.request_repaint();
    }
}

pub fn any_scrolling(ctx: &egui::Context, sheets: &[Sheet]) -> bool {
    sheets.iter().any(|sheet| {
        sheet.laid.scrolls.iter().any(|s| {
            super::build::is_moving(ctx, s.id)
                || super::build::is_moving(ctx, super::layout::across_id(s.id))
        })
    })
}

fn drag_rails(ctx: &egui::Context, prev: &Laid, kit: &Kit, origin: egui::Pos2) {
    for (scroll, rail) in prev.rails(&kit.frame) {
        if let Some(response) = ctx.read_response(scroll.with("scrollbar"))
            && let Some(offset) = kit_ui::rail_offset(&response, &rail, origin)
        {
            super::build::set_offset(ctx, scroll, offset);
        }
    }
}

pub struct Surface<'a> {
    pub id: Id,
    pub label: &'a str,
    pub order: egui::Order,
    pub padding: Vec2,
    pub width: Option<f32>,
    pub min_width: f32,
    pub max_height: Option<f32>,
    pub interactable: bool,
    pub scrim: bool,
    pub radius: Option<RadiusRole>,
    pub material: scene_style::FloatingSurface,
    pub page: bool,
    pub elevation: Option<scene_style::ElevationRole>,
    pub kept: Option<Arc<Laid>>,
}

pub struct Hosted<R> {
    pub inner: R,
    pub rect: egui::Rect,
    pub scope: PopoverScope,
    pub layer: egui::LayerId,
    pub laid: Arc<Laid>,
    pub origin: egui::Pos2,
}

pub fn notice<R>(ctx: &egui::Context, kit: &Kit, id: Id, bounds: egui::Rect, anchor: egui::Align2, opacity: f32, add: impl FnOnce(&mut Menu<'_>) -> R) -> Hosted<R> {
    let kit = kit.floating().compact();
    let c = kit.c;
    let pad = Vec2::new((c.notice_pad_x - kit.menu.pad_x).max(0.0), (c.notice_pad_y - kit.menu.pad_y).max(0.0));
    let shape = Surface {
        id,
        label: "",
        order: egui::Order::Middle,
        padding: pad,
        width: None,
        min_width: 0.0,
        max_height: Some(bounds.height()),
        interactable: true,
        scrim: false,
        radius: Some(c.overlay_radius),
        material: scene_style::FloatingSurface::Menu,
        page: false,
        elevation: None,
        kept: None,
    };
    let place = |size| anchor.align_size_within_rect(size, bounds).min;
    let hosted = surface(ctx, &kit, &shape, PopoverScope::opened(false, false), opacity, place, |m| {
        let width = (bounds.width().min(c.modal_width) - pad.x - pad.x).max(0.0);
        m.boxed(Style { max_size: Size { width: length(width), height: auto() }, ..super::build::column(c.menu_item_gap) }, add)
    });
    kit_ui::record_active_popover(ctx, id, false);
    hosted
}

pub fn page<R>(ctx: &egui::Context, kit: &Kit, id: Id, area: egui::Rect, add: impl FnOnce(&mut Menu<'_>) -> R) -> Hosted<R> {
    let shape = Surface {
        id,
        label: "",
        order: egui::Order::Background,
        padding: Vec2::ZERO,
        width: Some(area.width()),
        min_width: area.width(),
        max_height: Some(area.height()),
        interactable: true,
        scrim: false,
        radius: None,
        material: scene_style::FloatingSurface::Menu,
        page: true,
        elevation: None,
        kept: None,
    };
    let fresh = last_laid(ctx, id).is_none();
    surface(ctx, kit, &shape, PopoverScope::opened(fresh, false), 1.0, |_| area.min, |m| {
        m.boxed(Style { size: Size { width: auto(), height: length(area.height()) }, ..super::build::column(0.0) }, add)
    })
}

pub fn surface<R>(ctx: &egui::Context, kit: &Kit, surface: &Surface<'_>, scope: PopoverScope, opacity: f32, place: impl Fn(Vec2) -> egui::Pos2, add: impl FnOnce(&mut Menu<'_>) -> R) -> Hosted<R> {
    let c = kit.c;
    let prev = if scope.just_opened { Arc::new(Laid::default()) } else { last_laid(ctx, surface.id).unwrap_or_default() };
    let estimated = if prev.size.0 > 0.0 { Vec2::new(prev.size.0, prev.size.1) } else { Vec2::new(surface.width.unwrap_or(surface.min_width.max(c.menu_width)), c.popover_initial_extent) };
    let viewport = ctx.content_rect();
    let origin = place(estimated);
    let layer = egui::LayerId::new(surface.order, surface.id);
    if surface.interactable {
        wheel(ctx, &prev, origin, layer, kit.menu.row_height);
        drag_rails(ctx, &prev, kit, origin);
        tick_scrolls(ctx, &prev, kit.reduced);
    }
    let slot = reserve(ctx);
    let pad = surface.padding;
    let root = Style {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::STRETCH,
        padding: taffy::Rect { left: length(pad.x), right: length(pad.x), top: length(pad.y), bottom: length(pad.y) },
        overflow: taffy::Point { x: taffy::Overflow::Clip, y: taffy::Overflow::Clip },
        ..Default::default()
    };
    let max_w = if surface.width.is_some() { viewport.width() } else { (viewport.width() - c.popover_edge - c.popover_edge).max(c.popover_min_size) };
    let max_h = surface.max_height.unwrap_or_else(|| (viewport.height() - c.popover_edge - c.popover_edge).max(c.popover_min_size));
    let bounds = Bounds { width: surface.width.map(|w| w.min(max_w)), min_width: surface.min_width, max: (max_w, max_h) };
    let area = egui::Area::new(surface.id).order(surface.order).fade_in(false).fixed_pos(origin).constrain(false).interactable(surface.interactable).show(ctx, |ui| {
        ui.multiply_opacity(opacity);
        if !surface.label.is_empty() {
            ctx.accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(surface.label);
            });
        }
        let plate = egui::Rect::from_min_size(origin, estimated);
        ui.allocate_rect(plate, egui::Sense::hover());
        let mut menu = Menu::new(ui, kit.clone(), scope, surface.id.with("menu root"), root, Arc::clone(&prev), origin);
        let inner = menu.scroll(surface.id.with("menu scroll"), (max_h - pad.y - pad.y).max(0.0), add);
        let (nodes, scope) = menu.finish();
        if surface.interactable {
            for (scroll, rail) in prev.rails(&kit.frame) {
                let rect = super::egui_rect(rail.hit(kit.frame.click_slop)).translate(origin.to_vec2());
                ui.interact(rect, scroll.with("scrollbar"), egui::Sense::CLICK | egui::Sense::DRAG);
            }
        }
        (inner, nodes, scope)
    });
    let (inner, nodes, scope) = area.inner;
    let laid = surface.kept.clone().unwrap_or_else(|| {
        let measure = super::measure(ctx);
        let text = Text { tokens: &kit.tokens, measure: &*measure };
        Arc::new(super::lay_out(&nodes, bounds, &text, &|id| super::build::offset_of(ctx, id)))
    });
    let moved = laid.items.len() != prev.items.len() || laid.items.iter().zip(&prev.items).any(|(now, was)| now.key != was.key || now.rect != was.rect);
    if moved || (laid.size.0 - estimated.x).abs() > 1.0 || (laid.size.1 - estimated.y).abs() > 1.0 {
        ctx.request_repaint();
    }
    let origin = if !scope.just_opened && surface.interactable && surface.order != egui::Order::Middle { origin } else { place(Vec2::new(laid.size.0, laid.size.1)) };
    let rect = egui::Rect::from_min_size(origin, Vec2::new(laid.size.0, laid.size.1));
    ctx.data_mut(|data| data.insert_temp(laid_id(surface.id), Arc::clone(&laid)));
    let scrim = surface.scrim.then(|| super::from_egui(viewport));
    fill(ctx, slot, Sheet { id: surface.id, origin: (origin.x, origin.y), laid: Arc::clone(&laid), opacity, radius: surface.radius, surface: surface.material, elevation: surface.elevation, scrim, layer, page: surface.page });
    let overlay = if surface.scrim { kit_ui::Overlay::Modal } else { kit_ui::Overlay::Popover };
    kit_ui::record_active(ctx, surface.id, (surface.interactable && !surface.page).then_some(overlay));
    Hosted { inner, rect, scope, layer, laid, origin }
}

enum Tabbed {
    Walked,
    Left,
}

fn tabbed(ctx: &egui::Context, layer: egui::LayerId) -> Option<Tabbed> {
    let back = ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. } if !modifiers.ctrl && !modifiers.alt && !modifiers.command => Some(modifiers.shift),
            _ => None,
        })
    })?;
    let focused = ctx.memory(|memory| memory.focused());
    let held = focused.and_then(|id| ctx.read_response(id)).map(|response| response.layer_id);
    if let Some(held) = held.filter(|held| *held != layer)
        && ctx.memory(|memory| memory.layer_ids().skip_while(|at| *at != layer).any(|at| at == held))
    {
        return None;
    }
    let stops: Vec<Id> = ctx.viewport(|viewport| viewport.prev_pass.widgets.get_layer(layer).filter(|widget| widget.enabled && widget.sense.is_focusable()).map(|widget| widget.id).collect());
    let Some(at) = focused.filter(|_| held == Some(layer)).and_then(|id| stops.iter().position(|stop| *stop == id)) else { return Some(Tabbed::Left) };
    let to = if back { (at + stops.len() - 1) % stops.len() } else { (at + 1) % stops.len() };
    ctx.memory_mut(|memory| {
        memory.move_focus(egui::FocusDirection::None);
        memory.request_focus(stops[to]);
    });
    Some(Tabbed::Walked)
}

pub fn popover<R>(ctx: &egui::Context, kit: &Kit, config: PopoverConfig<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> PopoverResponse<R> {
    let kit = kit.floating().compact();
    let c = kit.c;
    let frame_nr = ctx.cumulative_frame_nr();
    let session_key = config.id.with("menu session");
    let previous = ctx.data(|data| data.get_temp::<Session>(session_key));
    let just_opened = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let opener = if just_opened { config.opener.or_else(|| ctx.memory(|memory| memory.focused())) } else { previous.and_then(|s| s.opener).or(config.opener) };
    let viewport = ctx.content_rect();
    let opacity = opening(ctx, &kit, config.id);
    let offset_y = -c.popover_in_offset * (1.0 - opacity);
    let scope = PopoverScope::opened(just_opened, kit_ui::keyboard_led(ctx));
    let opening = previous.filter(|_| !just_opened).and_then(|session| session.opening);
    let origin = config.anchor_origin.to_vec2();
    let mut anchor = config.anchor;
    if let Some(opening) = opening {
        anchor.rect = opening.relative_anchor.translate(origin);
    }
    let fixed_top = opening.map(|opened| kit_ui::popover_placement(&c, anchor, opened.size, viewport, config.align).y);
    let mut max_height = config.max_height;
    if let Some(top) = fixed_top {
        let available = viewport.bottom() - c.popover_edge - top;
        max_height = Some(max_height.unwrap_or(available).min(available).max(0.0));
    }
    let shape = Surface {
        id: config.id,
        label: config.label,
        order: config.order,
        padding: config.padding.unwrap_or(Vec2::splat(kit.menu.popover_pad)),
        width: config.width,
        min_width: config.min_width.unwrap_or(c.widget_menu_min_width).max(opening.map_or(0.0, |opened| opened.size.x)),
        max_height,
        interactable: true,
        scrim: false,
        radius: Some(c.overlay_radius),
        material: scene_style::FloatingSurface::Menu,
        page: false,
        elevation: None,
        kept: None,
    };
    let place = |estimated: Vec2| {
        let base = kit_ui::popover_placement(&c, anchor, estimated, viewport, config.align);
        egui::pos2(base.x, fixed_top.unwrap_or(base.y) + offset_y)
    };
    let walked = if just_opened { None } else { tabbed(ctx, egui::LayerId::new(config.order, config.id)) };
    let Hosted { inner, rect, scope, .. } = surface(ctx, &kit, &shape, scope, opacity, place, add);
    let escape = !scope.escape_consumed && ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let outside_click = !just_opened && !scope.keep_open && ctx.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|pt| !rect.contains(pt) && !config.anchor.rect.contains(pt)));
    let close_reason = if scope.close_requested {
        Some(CloseReason::Programmatic)
    } else if escape {
        Some(CloseReason::Escape)
    } else if outside_click {
        Some(CloseReason::OutsideClick)
    } else if matches!(walked, Some(Tabbed::Left)) {
        Some(CloseReason::TabbedAway)
    } else {
        None
    };
    let closed = close_reason.is_some();
    if closed {
        ctx.data_mut(|data| data.remove::<Session>(session_key));
        kit_ui::record_active_popover(ctx, config.id, false);
        if close_reason == Some(CloseReason::TabbedAway) {
            kit_ui::forget_opener(ctx, config.id);
        }
        if matches!(close_reason, Some(CloseReason::Escape | CloseReason::Programmatic))
            && kit_ui::keyboard_led(ctx)
            && let Some(target) = opener
        {
            ctx.memory_mut(|memory| memory.request_focus(target));
        }
    } else {
        let opening = scope.expand_in_place.then(|| opening.unwrap_or_else(|| Opening { size: rect.size(), relative_anchor: anchor.rect.translate(-origin) }));
        ctx.data_mut(|data| data.insert_temp(session_key, Session { last_frame: frame_nr, opening, opener }));
        kit_ui::record_active_popover(ctx, config.id, true);
    }
    PopoverResponse { inner, rect, closed, close_reason }
}
