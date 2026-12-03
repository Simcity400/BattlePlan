use std::f32::consts::{FRAC_PI_4, TAU};
use std::hash::Hash;

use scene_marks::{Key, Node, Point, Rect, RectStyle, Role, ShapedText, Stamp};
use scene_style::{RadiusRole, SpaceRole, TypeRole};

use crate::body::{Body, EmptyReason, NOTHING_RANKED, NOTHING_SHOWN, StateText};
use crate::ctx::{Ctx, baseline};
use crate::family::Skeleton;
use crate::out::{Out, Pulse};
use crate::paint::hatch;
use crate::pose::seconds;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Icon {
    None,
    Clock,
    Slashed,
    Warning,
    Failure,
}

pub fn warning_rects(count: usize, body: Rect, top: f32, cx: &Ctx<'_>) -> Vec<Rect> {
    let h = cx.styles.table.warning_height;
    (0..count).map(|i| Rect::new(body.x0, top + h * i as f32, body.x1, top + h * (i + 1) as f32)).collect()
}

pub fn warning_text(warning: &str, body: Rect, cx: &Ctx<'_>) -> ShapedText {
    cx.shape(warning, TypeRole::Label, Some(body.width()))
}

pub fn warning_marks<T: Hash + Clone>(family: &'static str, lines: &[(Rect, ShapedText)], warnings: &[std::sync::Arc<str>], parent: Option<Key>, cx: &Ctx<'_>, out: &mut Out<T>) {
    for (i, (rect, text)) in lines.iter().enumerate() {
        let key = Key::of((family, "warning", i));
        out.b.text(key, Point::new(rect.x0, baseline(rect.y0, rect.height(), text)), text, cx.ink(cx.styles.table.warning_ink));
        let node = Node::new(key, Role::Alert, *rect).name(warnings.get(i).map_or_else(String::new, ToString::to_string));
        match parent {
            Some(parent) => out.b.node_in(node, parent),
            None => out.node(node),
        };
    }
}

pub struct Nothing<'a> {
    pub said: Option<&'a str>,
    pub detail: Option<&'a str>,
    pub ranked: bool,
}

pub fn nothing<T: Hash + Clone>(family: &'static str, hour: i32, said: &Nothing<'_>, warnings: (&[(Rect, ShapedText)], &[std::sync::Arc<str>]), body: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    out.clock(hour);
    let message = said.said.unwrap_or(if said.ranked { NOTHING_RANKED } else { NOTHING_SHOWN });
    let mut content = std::hash::DefaultHasher::new();
    let finish = |h: &std::hash::DefaultHasher| std::hash::Hasher::finish(h);
    (family, message, said.detail, warnings.1, [body.x0, body.y0, body.x1, body.y1].map(f32::to_bits)).hash(&mut content);
    out.group(Key::of((family, "nothing")), Stamp::of(finish(&content)), |out| {
        warning_marks(family, warnings.0, warnings.1, None, cx, out);
        let top = warnings.0.last().map_or(body.y0, |(r, _)| r.y1);
        let partial = said.detail.is_some() || !warnings.1.is_empty();
        let state = Body::Empty { reason: EmptyReason::Nothing { message: Some(message.to_owned()), partial } };
        let text = StateText { title: Some(message.to_owned()), detail: said.detail.map(str::to_owned), ..StateText::default() };
        marks(&state, &text, Skeleton::Rows, Rect::new(body.x0, top, body.x1, body.y1), cx, out);
    });
}

pub fn opacity(body: &Body, cx: &Ctx<'_>) -> f32 {
    match body {
        Body::Held { .. } => cx.styles.frame.held_opacity,
        _ => 1.0,
    }
}

pub fn marks<T: Hash + Clone>(body: &Body, text: &StateText, skeleton: Skeleton, rect: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let icon = match body {
        Body::Picture | Body::Waiting | Body::Held { .. } => return,
        Body::Loading { label_shown, .. } => {
            skeleton_marks(skeleton, rect, cx, out);
            if !label_shown {
                out.wake_after(f.loading_label_delay_ms);
            }
            if let Some(title) = &text.title {
                let t = cx.shape(title, TypeRole::Body, Some(rect.width()));
                let at = Point::new((rect.centre().x - f32::midpoint(t.width, 0.0)).round(), baseline(rect.y0, rect.height(), &t));
                out.b.text(Key::of(("state", "label")), at, &t, cx.ink(cx.styles.frame.state_label_ink));
                out.node(Node::new(Key::of(("state", "status")), Role::Status, rect).name(title.clone()));
            }
            return;
        }
        Body::OutsideRecording { .. } => Icon::Clock,
        Body::NotRecorded { .. } => Icon::Slashed,
        Body::Refused { .. } => Icon::Warning,
        Body::Failed { .. } => Icon::Failure,
        Body::NotApplicable { .. } | Body::Empty { .. } | Body::Choose { .. } => Icon::None,
    };
    let quiet = matches!(body, Body::NotApplicable { .. } | Body::Empty { .. });
    let partial = matches!(body, Body::Empty { reason: EmptyReason::Nothing { partial: true, .. } });

    let pad = cx.space(SpaceRole::Lg);
    let width = f.state_max_width.min(rect.width() - pad - pad).max(0.0);
    let gap = f.state_line_gap;
    let title_role = if quiet { TypeRole::Body } else { TypeRole::BodyStrong };
    let title_ink = if quiet { cx.styles.frame.state_quiet_title_ink } else { cx.styles.frame.state_title_ink };
    let titles: Vec<ShapedText> = text.title.as_deref().map(|t| cx.wrap(t, title_role, width)).unwrap_or_default();
    let swatch = if partial { f.partial_swatch + cx.space(SpaceRole::Sm) } else { 0.0 };
    let details: Vec<ShapedText> = text.detail.as_deref().map(|t| cx.wrap(t, TypeRole::Body, width - swatch)).unwrap_or_default();
    let line = cx.ty(TypeRole::Body).line_height;
    let btn_pad = cx.space(SpaceRole::Lg);
    let btn_gap = cx.space(SpaceRole::Sm);
    let buttons: Vec<(ShapedText, f32)> = text
        .actions
        .iter()
        .map(|a| {
            let t = cx.shape(a.label(), TypeRole::Ui, None);
            let w = (btn_pad + t.width + btn_pad).ceil();
            (t, w)
        })
        .collect();
    let row_w = buttons.iter().map(|(_, w)| w).sum::<f32>() + buttons.len().saturating_sub(1) as f32 * btn_gap;

    let disc = if icon == Icon::None { 0.0 } else { f.state_icon_disc + gap + gap };
    let lines = (titles.len() + details.len()) as f32 * line + if details.is_empty() || titles.is_empty() { 0.0 } else { gap };
    let actions = if buttons.is_empty() { 0.0 } else { cx.space(SpaceRole::Md) + f.state_button_height };
    let total = disc + lines + actions;
    let mut y = (rect.centre().y - f32::midpoint(total, 0.0)).round().max(rect.y0);
    let cxm = rect.centre().x;

    if matches!(body, Body::NotRecorded { .. }) {
        out.b.hatch(Key::of(("state", "hatch")), rect, &hatch(cx, cx.radius(RadiusRole::Control)));
        let block_w = width.max(row_w);
        let plate = Rect::new(cxm - f32::midpoint(block_w, 0.0) - f.plate_pad, y - f.plate_pad, cxm + f32::midpoint(block_w, 0.0) + f.plate_pad, y + total + f.plate_pad);
        out.b.rect(Key::of(("state", "plate")), plate.round(), &RectStyle::fill(cx.ink(cx.styles.frame.state_plate)).radius(cx.radius(RadiusRole::Control)));
    }

    if icon != Icon::None {
        let d = Rect::from_size((cxm - f32::midpoint(f.state_icon_disc, 0.0)).round(), y, f.state_icon_disc, f.state_icon_disc);
        icon_marks(icon, d, cx, out);
        y = d.y1 + gap + gap;
    }
    let mut spoken = Vec::new();
    for (i, t) in titles.iter().enumerate() {
        let at = Point::new((cxm - f32::midpoint(t.width, 0.0)).round(), baseline(y, line, t));
        out.b.text(Key::of(("state", "title", i)), at, t, cx.ink(title_ink));
        y += line;
    }
    spoken.extend(text.title.clone());
    if !titles.is_empty() && !details.is_empty() {
        y += gap;
    }
    for (i, t) in details.iter().enumerate() {
        let x = (cxm - f32::midpoint(t.width + swatch, 0.0)).round();
        if partial && i == 0 {
            let s = Rect::from_size(x, (y + f32::midpoint(line, -f.partial_swatch)).round(), f.partial_swatch, f.partial_swatch);
            out.b.hatch(Key::of(("state", "swatch")), s, &hatch(cx, cx.radius(RadiusRole::Mark)));
        }
        out.b.text(Key::of(("state", "detail", i)), Point::new(x + swatch, baseline(y, line, t)), t, cx.ink(cx.styles.frame.state_detail_ink));
        y += line;
    }
    spoken.extend(text.detail.clone());
    let role = if text.alert { Role::Alert } else { Role::Status };
    out.node(Node::new(Key::of(("state", "status")), role, rect).name(spoken.join(" ")));

    if !buttons.is_empty() {
        y += cx.space(SpaceRole::Md);
        let mut x = (cxm - f32::midpoint(row_w, 0.0)).round();
        for (action, (t, w)) in text.actions.iter().zip(&buttons) {
            let r = Rect::from_size(x, y, *w, f.state_button_height);
            let key = Key::of(("state", "button", action.label()));
            let (fill, ink) = if action.primary() { (cx.styles.frame.state_primary_button_band, cx.styles.frame.state_primary_button_ink) } else { (cx.styles.frame.state_button_band, cx.styles.frame.state_button_ink) };
            out.b.rect(key, r, &RectStyle::fill(cx.ink(fill)).radius(cx.radius(RadiusRole::Chip)));
            out.b.text(key.child("label"), Point::new((r.centre().x - f32::midpoint(t.width, 0.0)).round(), baseline(r.y0, r.height(), t)), t, cx.ink(ink));
            let hit = r.centred(r.width().max(f.hit_target), r.height().max(f.hit_target));
            let hit_key = out.hit_action(action.clone(), hit);
            out.node(Node::new(hit_key, Role::Button, r).name(action.label()));
            x += w + btn_gap;
        }
    }
}

fn icon_marks<T: Hash + Clone>(icon: Icon, d: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let (disc, ink) = match icon {
        Icon::Warning => (cx.ink(f.state_warning_band).with_alpha(f.state_disc_opacity), cx.ink(f.state_warning_mark)),
        Icon::Failure => (cx.ink(f.state_failure_band).with_alpha(f.state_disc_opacity), cx.ink(f.state_failure_mark)),
        _ => (cx.ink(f.state_info_band), cx.ink(f.state_info_mark)),
    };
    let key = Key::of(("state", "icon"));
    out.b.rect(key, d, &RectStyle::fill(disc).radius(d.width()));
    let c = d.centre();
    let r = f32::midpoint(f.state_icon_disc, 0.0) - cx.space(SpaceRole::Sm);
    let w = f.state_icon_stroke;
    match icon {
        Icon::Clock | Icon::Slashed => {
            out.b.sector(key.child("ring"), c, (r - w, r), (0.0, TAU), 0.0, ink);
            if icon == Icon::Clock {
                out.b.line(key.child("h"), (c, Point::new(c.x, c.y - r + cx.space(SpaceRole::Xs))), w, ink);
                out.b.line(key.child("m"), (c, Point::new(c.x + r - cx.space(SpaceRole::Sm), c.y)), w, ink);
            } else {
                let (s, k) = (FRAC_PI_4.sin() * r, FRAC_PI_4.cos() * r);
                out.b.line(key.child("slash"), (Point::new(c.x - s, c.y + k), Point::new(c.x + s, c.y - k)), w, ink);
            }
        }
        Icon::Warning | Icon::Failure => {
            let t = cx.shape("!", TypeRole::Title, None);
            out.b.text(key.child("mark"), Point::new((c.x - f32::midpoint(t.width, 0.0)).round(), baseline(d.y0, d.height(), &t)), &t, ink);
        }
        Icon::None => {}
    }
}

fn skeleton_marks<T: Hash + Clone>(kind: Skeleton, rect: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    out.pulse(Pulse {
        key: Key::of(("state", "skeleton")),
        low: f.skeleton_low_opacity,
        high: f.skeleton_high_opacity,
        period: seconds(f.pulse_ms),
        only_playing: false,
    });
    let fill = cx.ink(cx.styles.frame.skeleton_ground);
    let radius = cx.radius(RadiusRole::Mark);
    let style = RectStyle::fill(fill).radius(radius);
    match kind {
        Skeleton::Rows => {
            let row = f.skeleton_row_height;
            let bar = f.skeleton_bar_height;
            let t = &cx.styles.table;
            let count = (rect.height() / row).floor().max(0.0) as usize;
            for i in 0..count {
                let top = rect.y0 + row * i as f32;
                let mid = top + f32::midpoint(row, 0.0);
                let flag = Rect::from_size(rect.x0, (mid - f32::midpoint(t.flag_h, 0.0)).round(), t.flag_w, t.flag_h);
                let name_x = flag.x1 + t.flag_gap;
                let name = Rect::from_size(name_x, (mid - f32::midpoint(bar, 0.0)).round(), rect.width() * f.skeleton_name_ratio, bar);
                let fig = Rect::new(rect.x1 - f.skeleton_figure_width, name.y0, rect.x1, name.y1);
                let bar_w = (fig.x0 - name.x1 - t.flag_gap - t.flag_gap).max(0.0) * f.skeleton_bar_ratio;
                out.b.rect(Key::of(("skeleton", "flag", i)), flag, &style);
                out.b.rect(Key::of(("skeleton", "name", i)), name, &style);
                out.b.rect(Key::of(("skeleton", "bar", i)), Rect::from_size(name.x1 + t.flag_gap, name.y0, bar_w, bar), &style);
                out.b.rect(Key::of(("skeleton", "fig", i)), fig, &style);
            }
        }
        Skeleton::Ring => {
            let r = rect.width().min(rect.height()) * f.skeleton_ring_ratio;
            let c = Point::new(rect.x0 + r + cx.space(SpaceRole::Lg), rect.centre().y);
            out.b.sector(Key::of(("skeleton", "ring")), c, (r * f.skeleton_name_ratio, r), (0.0, TAU), 0.0, fill);
        }
        Skeleton::Lines => {
            let n = f.skeleton_line_count.max(1);
            let step = rect.height() / (n as f32 + 1.0);
            for i in 0..n {
                let y = rect.y0 + step * (i as f32 + 1.0);
                let tilt = step * f.skeleton_name_ratio * if i % (n.max(1) + 1) == 0 { 1.0 } else { -1.0 };
                out.b.line(Key::of(("skeleton", "line", i)), (Point::new(rect.x0, y + tilt), Point::new(rect.x1, y - tilt)), cx.styles.frame.state_icon_stroke, fill);
            }
        }
    }
    out.still();
}
