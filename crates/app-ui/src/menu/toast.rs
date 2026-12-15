use egui::{Id, Vec2};
use scene_style::{ColourRole, TypeRole};

use super::build::{self, Menu};
use super::host::{Hosted, Surface, surface};
use crate::components::{Kind as ButtonKind, Kit, PopoverScope, Size as ButtonSize};
use crate::icons::Icon;

pub const CLOSE: &str = "Close";

pub struct Toast<'a> {
    pub id: Id,
    pub icon: Icon,
    pub tone: ColourRole,
    pub text: &'a str,
    pub action: Option<&'a str>,
    pub countdown: Option<Countdown>,
    pub lasts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    pub left: f64,
    pub total: f64,
}

impl Countdown {
    pub fn seconds(self) -> u32 {
        self.left.ceil().max(0.0) as u32
    }

    pub fn share(self, reduced: bool) -> f32 {
        let left = if reduced { self.left.ceil() } else { self.left };
        if self.total > 0.0 { (left / self.total).clamp(0.0, 1.0) as f32 } else { 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Shown,
    Action,
    Closed,
    Expired,
}

#[derive(Clone, Copy, Debug)]
struct Session {
    shown_at: f64,
    last_frame: u64,
}

pub fn body(m: &mut Menu<'_>, toast: &Toast<'_>) -> Outcome {
    let c = m.kit.c;
    let mut outcome = Outcome::Shown;
    m.boxed(build::row(c.notice_gap), |m| {
        m.icon(toast.icon, m.kit.menu.icon, toast.tone, false);
        m.said(toast.text, TypeRole::BodyStrong, c.overlay_ink, egui::accesskit::Role::Status);
        if let Some(action) = toast.action {
            let response = m.button_as(toast.id.with("action"), ButtonKind::Quiet, ButtonSize::Small, None, action, true);
            if let Some(countdown) = toast.countdown {
                m.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(action);
                    node.set_description(format!("{} seconds left", countdown.seconds()));
                });
            }
            if response.clicked() {
                outcome = Outcome::Action;
            }
        }
        if let Some(countdown) = toast.countdown {
            let reduced = m.kit.reduced;
            m.ring(c.menu_icon_size, countdown.share(reduced), c.overlay_ink);
        }
        if toast.lasts && m.icon_button(toast.id.with("close"), Icon::Close, CLOSE, false, crate::components::Availability::Open).clicked() {
            outcome = Outcome::Closed;
        }
    });
    outcome
}

fn lane_id() -> Id {
    Id::new("toast lane")
}

pub fn hold_lane(ctx: &egui::Context, height: f32) {
    ctx.data_mut(|data| data.insert_temp(lane_id(), height));
}

pub fn toast(ctx: &egui::Context, kit: &Kit, toast: &Toast<'_>) -> Outcome {
    let kit = kit.floating().compact();
    let c = kit.c;
    let frame_nr = ctx.cumulative_frame_nr();
    let now = ctx.input(|input| input.time);
    let key = toast.id.with("toast session");
    let previous = ctx.data(|data| data.get_temp::<Session>(key));
    let just_shown = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let mut shown_at = if just_shown { now } else { previous.map_or(now, |s| s.shown_at) };
    let in_seconds = f64::from(kit.tokens.motion.overlay_in.seconds());
    let elapsed = (now - shown_at).max(0.0);
    let (opacity, rise) = if kit.reduced || in_seconds <= 0.0 || elapsed >= in_seconds {
        (1.0, 0.0)
    } else {
        let eased = kit.tokens.motion.overlay_in.progress(elapsed as f32);
        (eased, c.popover_in_offset * (1.0 - eased))
    };
    let viewport = ctx.content_rect();
    let shape = Surface { id: toast.id, label: "", order: egui::Order::Foreground, padding: Vec2::new(c.notice_pad_x, kit.menu.compact_pad), width: None, min_width: 0.0, max_height: None, interactable: true, scrim: false, radius: Some(c.overlay_radius), material: scene_style::FloatingSurface::Menu, elevation: None };
    let held = ctx.data(|data| data.get_temp::<f32>(lane_id())).unwrap_or_default();
    let place = |size: Vec2| egui::pos2(viewport.center().x - crate::frame::half(size.x), viewport.bottom() - c.toast_edge - held - size.y + rise);
    let Hosted { inner, rect, .. } = surface(ctx, &kit, &shape, PopoverScope::opened(just_shown, false), opacity, place, |m| body(m, toast));
    if ctx.input(|input| input.pointer.hover_pos().is_some_and(|at| rect.contains(at))) {
        shown_at = now - in_seconds.min(elapsed);
    }
    let lasts = std::time::Duration::from_millis(u64::from(c.toast_ms)).as_secs_f64();
    let outcome = if inner != Outcome::Shown {
        inner
    } else if toast.lasts && now - shown_at >= lasts {
        Outcome::Expired
    } else if toast.lasts {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((lasts - (now - shown_at)).max(0.0)));
        Outcome::Shown
    } else {
        Outcome::Shown
    };
    if outcome == Outcome::Shown {
        ctx.data_mut(|data| data.insert_temp(key, Session { shown_at, last_frame: frame_nr }));
    } else {
        ctx.data_mut(|data| data.remove::<Session>(key));
    }
    if opacity < 1.0 {
        ctx.request_repaint();
    }
    outcome
}
