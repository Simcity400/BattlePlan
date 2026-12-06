use egui::{Id, Vec2};

use super::build::Menu;
use super::host::{Hosted, Surface, surface};
use crate::components::{self as kit_ui, Kit, PopoverScope};

#[derive(Clone, Copy, Debug)]
struct Session {
    opened_at: f64,
    last_frame: u64,
    opener: Option<Id>,
}

pub struct Modal<'a> {
    pub id: Id,
    pub label: &'a str,
    pub size: Vec2,
}

pub struct ModalResponse<R> {
    pub inner: R,
    pub rect: egui::Rect,
    pub dismissed: bool,
}

pub fn fitted(ctx: &egui::Context, kit: &Kit, most: Vec2) -> Vec2 {
    let edge = kit.c.popover_edge;
    let room = ctx.content_rect().size() - Vec2::splat(edge + edge);
    Vec2::new(most.x.min(room.x), most.y.min(room.y)).max(Vec2::splat(kit.c.popover_min_size))
}

pub fn modal<R>(ctx: &egui::Context, kit: &Kit, modal: &Modal<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> ModalResponse<R> {
    let kit = kit.floating();
    let c = kit.c;
    let frame_nr = ctx.cumulative_frame_nr();
    let now = ctx.input(|input| input.time);
    let session_key = modal.id.with("modal session");
    let previous = ctx.data(|data| data.get_temp::<Session>(session_key));
    let just_opened = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let opener = if just_opened { ctx.memory(|memory| memory.focused()) } else { previous.and_then(|s| s.opener) };
    let opened_at = if just_opened { now } else { previous.map_or(now, |s| s.opened_at) };
    let in_seconds = f64::from(kit.tokens.motion.overlay_in.seconds());
    let (opacity, rise) = if kit.reduced || in_seconds <= 0.0 {
        (1.0, 0.0)
    } else {
        let elapsed = (now - opened_at).max(0.0);
        if elapsed < in_seconds {
            ctx.request_repaint();
            let eased = kit.tokens.motion.overlay_in.progress(elapsed as f32);
            (eased, c.popover_in_offset * (1.0 - eased))
        } else {
            (1.0, 0.0)
        }
    };
    let viewport = ctx.content_rect();
    let backdrop = egui::Area::new(modal.id.with("backdrop")).order(egui::Order::Middle).fixed_pos(viewport.min).constrain(false).show(ctx, |ui| ui.interact(viewport, modal.id.with("backdrop hit"), egui::Sense::click()));
    ctx.memory_mut(|memory| memory.set_modal_layer(backdrop.response.layer_id));
    let size = fitted(ctx, &kit, modal.size);
    let shape = Surface { id: modal.id, label: modal.label, order: egui::Order::Foreground, padding: Vec2::ZERO, width: Some(size.x), min_width: size.x, max_height: Some(size.y), interactable: true, scrim: true };
    let scope = PopoverScope::opened(just_opened, kit_ui::keyboard_led(ctx));
    let place = |_: Vec2| egui::pos2(viewport.center().x - size.x / 2.0, viewport.center().y - size.y / 2.0 + rise);
    let Hosted { inner, rect, scope, .. } = surface(ctx, &kit, &shape, scope, opacity, place, |m| {
        m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(size.y) }, ..super::build::column(0.0) }, add)
    });
    let escape = !scope.escape_consumed && ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let dismissed = escape || (!just_opened && !scope.keep_open && backdrop.inner.clicked());
    if dismissed {
        ctx.data_mut(|data| data.remove::<Session>(session_key));
        if kit_ui::keyboard_led(ctx)
            && let Some(target) = opener
        {
            ctx.memory_mut(|memory| memory.request_focus(target));
        }
    } else {
        ctx.data_mut(|data| data.insert_temp(session_key, Session { opened_at, last_frame: frame_nr, opener }));
    }
    ModalResponse { inner, rect, dismissed }
}
