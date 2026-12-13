use std::sync::Arc;

use egui::{Id, Vec2};
use scene_style::RadiusRole;

use super::build::Menu;
use super::Laid;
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
    pub width: f32,
    pub height: Option<f32>,
    pub radius: Option<RadiusRole>,
}

pub struct ModalResponse<R> {
    pub inner: R,
    pub rect: egui::Rect,
    pub dismissed: bool,
    pub laid: Arc<Laid>,
    pub origin: egui::Pos2,
}

impl<R> ModalResponse<R> {
    pub fn rect_of(&self, key: Id) -> Option<egui::Rect> {
        self.laid.shown(key).map(|rect| super::egui_rect(rect.translate(self.origin.x, self.origin.y)))
    }

    pub fn whole_rect_of(&self, key: Id) -> Option<egui::Rect> {
        self.laid.get(key).map(|placed| super::egui_rect(placed.rect.translate(self.origin.x, self.origin.y)))
    }
}

fn session_key(id: Id) -> Id {
    id.with("modal session")
}

fn open_key() -> Id {
    Id::new("modal sessions open")
}

fn restore_key() -> Id {
    Id::new("modal focus restore")
}

pub fn closed(ctx: &egui::Context, id: Id) {
    let session = ctx.data_mut(|data| {
        let held = data.get_temp::<Session>(session_key(id));
        data.remove::<Session>(session_key(id));
        held
    });
    hand_back(ctx, session);
    kit_ui::record_active_popover(ctx, id, false);
}

fn hand_back(ctx: &egui::Context, session: Option<Session>) {
    if let Some(opener) = session.and_then(|session| session.opener).filter(|_| kit_ui::keyboard_led(ctx)) {
        ctx.data_mut(|data| data.insert_temp(restore_key(), opener));
    }
}

pub fn after_frame(ctx: &egui::Context) {
    let frame = ctx.cumulative_frame_nr();
    let open = ctx.data_mut(|data| data.remove_temp::<Vec<Id>>(open_key())).unwrap_or_default();
    let mut still = Vec::with_capacity(open.len());
    for id in open {
        match ctx.data(|data| data.get_temp::<Session>(session_key(id))) {
            Some(session) if session.last_frame < frame => {
                ctx.data_mut(|data| data.remove::<Session>(session_key(id)));
                hand_back(ctx, Some(session));
            }
            Some(_) => still.push(id),
            None => {}
        }
    }
    if !still.is_empty() {
        ctx.data_mut(|data| data.insert_temp(open_key(), still));
    }
    if let Some(opener) = ctx.data_mut(|data| {
        let held = data.get_temp::<Id>(restore_key());
        data.remove::<Id>(restore_key());
        held
    }) {
        ctx.memory_mut(|memory| memory.request_focus(opener));
    }
}

pub fn fade_out(ctx: &egui::Context, kit: &Kit, id: Id) {
    let open = ctx.data(|data| data.get_temp::<Session>(session_key(id))).is_some();
    closed(ctx, id);
    if open {
        super::host::ghost(ctx, kit, id);
    }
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
    let session_key = session_key(modal.id);
    let previous = ctx.data(|data| data.get_temp::<Session>(session_key));
    let just_opened = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let opener = if just_opened { ctx.memory(|memory| memory.focused()) } else { previous.and_then(|s| s.opener) };
    let opened_at = if just_opened { now + super::host::ghost_left(ctx, None).unwrap_or(0.0) } else { previous.map_or(now, |s| s.opened_at) };
    let in_seconds = f64::from(kit.tokens.motion.overlay_in.seconds());
    let (opacity, rise) = if kit.reduced || in_seconds <= 0.0 {
        (1.0, 0.0)
    } else {
        let elapsed = (now - opened_at).max(0.0);
        if elapsed < in_seconds {
            ctx.request_repaint();
            let eased = kit.tokens.motion.overlay_in.progress(elapsed as f32);
            (eased, c.modal_in_offset * (1.0 - eased))
        } else {
            (1.0, 0.0)
        }
    };
    let viewport = ctx.content_rect();
    let typing = ctx.memory(|memory| memory.focused()).is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some());
    let backdrop = egui::Area::new(modal.id.with("backdrop")).order(egui::Order::Middle).fixed_pos(viewport.min).constrain(false).show(ctx, |ui| ui.interact(viewport, modal.id.with("backdrop hit"), egui::Sense::CLICK));
    let width = modal.width;
    let shape = Surface { id: modal.id, label: modal.label, order: egui::Order::Foreground, padding: Vec2::ZERO, width: Some(width), min_width: width, max_height: modal.height, interactable: true, scrim: true, radius: modal.radius, material: scene_style::FloatingSurface::Dialog, elevation: Some(c.modal_elevation) };
    let scope = PopoverScope::opened(just_opened, kit_ui::keyboard_led(ctx));
    let place = |estimated: Vec2| {
        let centred = egui::Align2::CENTER_CENTER.align_size_within_rect(Vec2::new(width, modal.height.unwrap_or(estimated.y)), viewport).min.round();
        egui::pos2(centred.x, centred.y + rise)
    };
    let height = modal.height.map_or_else(taffy::prelude::auto, taffy::prelude::length);
    let Hosted { inner, rect, scope, laid, origin, .. } = surface(ctx, &kit, &shape, scope, opacity, place, |m| m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height }, ..super::build::column(0.0) }, add));
    let above = super::sheets(ctx).iter().skip_while(|sheet| sheet.id != modal.id).skip(1).any(|sheet| sheet.layer.order != egui::Order::Tooltip);
    let escape = !scope.escape_consumed && !typing && !above && ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let dismissed = escape || (!just_opened && !scope.keep_open && backdrop.inner.clicked());
    if dismissed {
        closed(ctx, modal.id);
    } else {
        ctx.memory_mut(|memory| memory.set_modal_layer(backdrop.response.layer_id));
        ctx.data_mut(|data| {
            data.insert_temp(session_key, Session { opened_at, last_frame: frame_nr, opener });
            let open = data.get_temp_mut_or_default::<Vec<Id>>(open_key());
            if !open.contains(&modal.id) {
                open.push(modal.id);
            }
        });
    }
    ModalResponse { inner, rect, dismissed, laid, origin }
}

pub fn dialog<R>(ctx: &egui::Context, kit: &Kit, id: Id, title: &str, add: impl FnOnce(&mut Menu<'_>) -> R) -> ModalResponse<R> {
    let c = kit.c;
    let width = fitted(ctx, kit, Vec2::new(c.modal_width, c.popover_min_size)).x;
    modal(ctx, kit, &Modal { id, label: title, width, height: None, radius: Some(c.overlay_radius) }, |m| {
        m.boxed(taffy::Style { padding: super::build::pad(c.modal_pad_x, c.modal_pad_y), ..super::build::column(c.popover_gap) }, |m| {
            m.wrapped(title, c.heading_font, c.overlay_ink);
            add(m)
        })
    })
}
