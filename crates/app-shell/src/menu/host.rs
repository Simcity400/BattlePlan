use std::sync::Arc;

use egui::{Id, Vec2};
use taffy::prelude::*;

use super::build::Menu;
use super::layout::{Bounds, Laid, Text};
use super::Sheet;
use crate::components::{self as kit_ui, CloseReason, Kit, PopoverConfig, PopoverResponse, PopoverScope};

#[derive(Clone, Copy, Debug)]
struct Session {
    opened_at: f64,
    last_frame: u64,
    opener: Option<Id>,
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

fn fill(ctx: &egui::Context, at: usize, sheet: Sheet) {
    ctx.data_mut(|data| {
        let shown = data.get_temp_mut_or_default::<Shown>(shown_id());
        if let Some(slot) = shown.sheets.get_mut(at) {
            *slot = Some(sheet);
        }
    });
}

pub fn sheets(ctx: &egui::Context) -> Vec<Sheet> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<Shown>(shown_id())).filter(|shown| shown.pass.saturating_add(1) >= pass).map(|shown| shown.sheets.into_iter().flatten().collect()).unwrap_or_default()
}

pub fn last_laid(ctx: &egui::Context, id: Id) -> Option<Arc<Laid>> {
    ctx.data(|data| data.get_temp::<Arc<Laid>>(laid_id(id)))
}

fn wheel(ctx: &egui::Context, prev: &Laid, origin: egui::Pos2, layer: egui::LayerId) {
    let Some(at) = ctx.pointer_hover_pos() else { return };
    let delta = ctx.input(|input| input.smooth_scroll_delta.y);
    if delta.abs() <= f32::EPSILON || ctx.layer_id_at(at) != Some(layer) {
        return;
    }
    let (x, y) = (at.x - origin.x, at.y - origin.y);
    let inside = |view: &scene_marks::Rect| x >= view.x0 && x <= view.x1 && y >= view.y0 && y <= view.y1;
    let target = prev.scrolls.iter().filter(|s| inside(&s.view) && s.content > s.view.height() + 1.0).min_by(|a, b| (a.view.width() * a.view.height()).total_cmp(&(b.view.width() * b.view.height())));
    if let Some(scrolled) = target {
        let most = (scrolled.content - scrolled.view.height()).max(0.0);
        super::build::set_offset(ctx, scrolled.id, (scrolled.offset - delta).clamp(0.0, most));
        ctx.input_mut(|input| input.smooth_scroll_delta.y = 0.0);
        ctx.request_repaint();
    }
}

pub fn popover<R>(ctx: &egui::Context, kit: &Kit, config: PopoverConfig<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> PopoverResponse<R> {
    let kit = kit.floating().compact();
    let c = kit.c;
    let frame_nr = ctx.cumulative_frame_nr();
    let now = ctx.input(|input| input.time);
    let session_key = config.id.with("menu session");
    let previous = ctx.data(|data| data.get_temp::<Session>(session_key));
    let just_opened = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let opener = if just_opened { config.opener.or_else(|| ctx.memory(|memory| memory.focused())) } else { previous.and_then(|s| s.opener).or(config.opener) };
    let opened_at = if just_opened { now } else { previous.map_or(now, |s| s.opened_at) };
    let prev = if just_opened { Arc::new(Laid::default()) } else { last_laid(ctx, config.id).unwrap_or_default() };
    let estimated = if prev.size.0 > 0.0 { Vec2::new(prev.size.0, prev.size.1) } else { Vec2::new(config.width.or(config.min_width).unwrap_or(c.menu_width), c.popover_initial_extent) };
    let viewport = ctx.content_rect();
    let base = kit_ui::popover_placement(&c, config.anchor, estimated, viewport, config.align);
    let in_seconds = f64::from(kit.tokens.motion.overlay_in.seconds());
    let (opacity, offset_y) = if kit.reduced || in_seconds <= 0.0 {
        (1.0, 0.0)
    } else {
        let elapsed = (now - opened_at).max(0.0);
        if elapsed < in_seconds {
            ctx.request_repaint();
            let eased = kit.tokens.motion.overlay_in.progress(elapsed as f32);
            (eased, -c.popover_in_offset * (1.0 - eased))
        } else {
            (1.0, 0.0)
        }
    };
    let origin = egui::pos2(base.x, base.y + offset_y);
    wheel(ctx, &prev, origin, egui::LayerId::new(config.order, config.id));
    let slot = reserve(ctx);
    let scope = PopoverScope::opened(just_opened, kit_ui::keyboard_led(ctx));
    let pad = config.padding.unwrap_or(Vec2::splat(c.popover_pad));
    let root = Style {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::STRETCH,
        padding: taffy::Rect { left: length(pad.x), right: length(pad.x), top: length(pad.y), bottom: length(pad.y) },
        overflow: taffy::Point { x: taffy::Overflow::Clip, y: taffy::Overflow::Clip },
        ..Default::default()
    };
    let max_w = (viewport.width() - c.popover_edge - c.popover_edge).max(c.popover_min_size);
    let max_h = config.max_height.unwrap_or_else(|| (viewport.height() - c.popover_edge - c.popover_edge).max(c.popover_min_size));
    let bounds = Bounds { width: config.width.map(|w| w.min(max_w)), min_width: config.min_width.unwrap_or(c.widget_menu_min_width), max: (max_w, max_h) };
    let area = egui::Area::new(config.id).order(config.order).fixed_pos(origin).constrain(false).show(ctx, |ui| {
        if !config.label.is_empty() {
            ctx.accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(config.label);
            });
        }
        let plate = egui::Rect::from_min_size(origin, estimated);
        ui.allocate_rect(plate, egui::Sense::hover());
        let mut menu = Menu::new(ui, kit.clone(), scope, config.id.with("menu root"), root, Arc::clone(&prev), origin);
        let inner = menu.scroll(config.id.with("menu scroll"), (max_h - pad.y - pad.y).max(0.0), add);
        let (nodes, scope) = menu.finish();
        (inner, nodes, scope)
    });
    let (inner, nodes, scope) = area.inner;
    let measure = super::measure(ctx);
    let text = Text { tokens: &kit.tokens, measure: &*measure };
    let laid = Arc::new(super::lay_out(&nodes, bounds, &text, &|id| super::build::offset_of(ctx, id)));
    if (laid.size.0 - estimated.x).abs() > 1.0 || (laid.size.1 - estimated.y).abs() > 1.0 || laid.items.len() != prev.items.len() {
        ctx.request_repaint();
    }
    let rect = egui::Rect::from_min_size(origin, Vec2::new(laid.size.0, laid.size.1));
    ctx.data_mut(|data| data.insert_temp(laid_id(config.id), Arc::clone(&laid)));
    fill(ctx, slot, Sheet { id: config.id, origin: (origin.x, origin.y), laid, opacity, radius: c.overlay_radius, scrim: None });
    let escape = !scope.escape_consumed && ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let outside_click = !just_opened && !scope.keep_open && ctx.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|pt| !rect.contains(pt) && !config.anchor.rect.contains(pt)));
    let close_reason = if scope.close_requested {
        Some(CloseReason::Programmatic)
    } else if escape {
        Some(CloseReason::Escape)
    } else if outside_click {
        Some(CloseReason::OutsideClick)
    } else {
        None
    };
    let closed = close_reason.is_some();
    if closed {
        ctx.data_mut(|data| data.remove::<Session>(session_key));
        kit_ui::record_active_popover(ctx, config.id, false);
        if close_reason != Some(CloseReason::OutsideClick)
            && kit_ui::keyboard_led(ctx)
            && let Some(target) = opener
        {
            ctx.memory_mut(|memory| memory.request_focus(target));
        }
    } else {
        ctx.data_mut(|data| data.insert_temp(session_key, Session { opened_at, last_frame: frame_nr, opener }));
        kit_ui::record_active_popover(ctx, config.id, true);
    }
    PopoverResponse { inner, rect, closed, close_reason }
}

#[derive(Clone, Copy, Debug)]
pub struct Modal<'a> {
    pub id: Id,
    pub label: &'a str,
    pub size: Vec2,
    pub radius: scene_style::RadiusRole,
}

pub struct ModalOut<R> {
    pub inner: R,
    pub laid: Arc<Laid>,
    pub origin: egui::Pos2,
    pub just_opened: bool,
}

impl<R> ModalOut<R> {
    pub fn rect_of(&self, key: Id) -> Option<egui::Rect> {
        self.laid.shown(key).map(|rect| super::egui_rect(rect.translate(self.origin.x, self.origin.y)))
    }

    pub fn whole_rect_of(&self, key: Id) -> Option<egui::Rect> {
        self.laid.get(key).map(|placed| super::egui_rect(placed.rect.translate(self.origin.x, self.origin.y)))
    }
}

pub fn modal<R>(ctx: &egui::Context, kit: &Kit, config: Modal<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> ModalOut<R> {
    let kit = kit.floating();
    let frame_nr = ctx.cumulative_frame_nr();
    let now = ctx.input(|input| input.time);
    let session_key = config.id.with("modal session");
    let previous = ctx.data(|data| data.get_temp::<Session>(session_key));
    let just_opened = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let opened_at = if just_opened { now } else { previous.map_or(now, |s| s.opened_at) };
    let prev = if just_opened { Arc::new(Laid::default()) } else { last_laid(ctx, config.id).unwrap_or_default() };
    let viewport = ctx.content_rect();
    let in_seconds = f64::from(kit.tokens.motion.overlay_in.seconds());
    let (opacity, rise) = if kit.reduced || in_seconds <= 0.0 {
        (1.0, 0.0)
    } else {
        let elapsed = (now - opened_at).max(0.0);
        if elapsed < in_seconds {
            ctx.request_repaint();
            let eased = kit.tokens.motion.overlay_in.progress(elapsed as f32);
            (eased, kit.c.popover_in_offset * (1.0 - eased))
        } else {
            (1.0, 0.0)
        }
    };
    let centred = egui::Align2::CENTER_CENTER.align_size_within_rect(config.size, viewport).min.round();
    let origin = egui::pos2(centred.x, centred.y + rise);
    wheel(ctx, &prev, origin, egui::LayerId::new(egui::Order::Foreground, config.id));
    let slot = reserve(ctx);
    let scope = PopoverScope::opened(just_opened, kit_ui::keyboard_led(ctx));
    let root = Style {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::STRETCH,
        size: Size { width: length(config.size.x), height: length(config.size.y) },
        overflow: taffy::Point { x: taffy::Overflow::Clip, y: taffy::Overflow::Clip },
        ..Default::default()
    };
    let area = egui::Area::new(config.id).kind(egui::UiKind::Modal).order(egui::Order::Foreground).fixed_pos(origin).constrain(false).interactable(true);
    let shown = egui::Modal::new(config.id).area(area).frame(egui::Frame::NONE).backdrop_color(egui::Color32::TRANSPARENT).show(ctx, |ui| {
        ctx.accesskit_node_builder(ui.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::Dialog);
            node.set_label(config.label);
        });
        ui.allocate_rect(egui::Rect::from_min_size(origin, config.size), egui::Sense::hover());
        let mut menu = Menu::new(ui, kit.clone(), scope, config.id.with("menu root"), root, Arc::clone(&prev), origin);
        let inner = add(&mut menu);
        let (nodes, _) = menu.finish();
        (inner, nodes)
    });
    let (inner, nodes) = shown.inner;
    let measure = super::measure(ctx);
    let text = Text { tokens: &kit.tokens, measure: &*measure };
    let bounds = Bounds { width: Some(config.size.x), min_width: config.size.x, max: (config.size.x, config.size.y) };
    let laid = Arc::new(super::lay_out(&nodes, bounds, &text, &|id| super::build::offset_of(ctx, id)));
    if laid.items.len() != prev.items.len() || laid.items.iter().zip(&prev.items).any(|(now, was)| now.key != was.key || now.rect != was.rect) {
        ctx.request_repaint();
    }
    ctx.data_mut(|data| data.insert_temp(laid_id(config.id), Arc::clone(&laid)));
    ctx.data_mut(|data| data.insert_temp(session_key, Session { opened_at, last_frame: frame_nr, opener: None }));
    kit_ui::record_active_popover(ctx, config.id, true);
    fill(ctx, slot, Sheet { id: config.id, origin: (origin.x, origin.y), laid: Arc::clone(&laid), opacity, radius: config.radius, scrim: Some(super::from_egui(viewport)) });
    ModalOut { inner, laid, origin, just_opened }
}

pub fn modal_closed(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|data| data.remove::<Session>(id.with("modal session")));
    kit_ui::record_active_popover(ctx, id, false);
}
