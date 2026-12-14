use std::hash::Hash;
use std::sync::Arc;

use scene_controls::Kind;
use scene_controls::metrics::{self, ButtonSize, Density};
use scene_controls::paint::{Live, Paint};
use scene_marks::{Key, Node, Point, Rect, RectStyle, Role, ShapedText, Stamp};
use scene_style::{RadiusRole, SpaceRole, TypeRole};

use crate::body::{Action, Body, NOTHING_RANKED, NOTHING_SHOWN, StateText};
use crate::ctx::{Ctx, baseline};
use crate::out::{Out, Pulse};
use crate::paint::hatch;
use crate::pose::seconds;

pub fn withhold(warnings: &[Arc<str>], hour: Option<i32>) {
    for warning in warnings {
        crate::missing::met(warning, None, hour);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lit {
    pub action: Action,
    pub pressed: bool,
}

pub struct Nothing<'a> {
    pub said: Option<&'a str>,
    pub why: Option<&'a crate::body::Why>,
    pub pick: Option<&'a crate::body::Pick>,
    pub ranked: bool,
}

impl<'a> Nothing<'a> {
    pub fn of(empty: Option<&'a crate::body::Empty>, ranked: bool) -> Self {
        Nothing { said: empty.map(crate::body::Empty::label), why: empty.and_then(crate::body::Empty::why), pick: empty.and_then(crate::body::Empty::pick), ranked }
    }
}

pub fn with_day(why: Option<&crate::body::Why>, hour: i32) -> String {
    let day = crate::date::format_day(hour);
    match why {
        Some(why) => why.on(&day),
        None => day,
    }
}

pub fn dated(body: &Body, text: StateText, hour: Option<i32>, page: bool) -> StateText {
    let telling = matches!(body, Body::Empty { .. } | Body::Blocked { .. } | Body::NotApplicable { .. } | Body::Choose { .. } | Body::NotRecorded { span: None, .. });
    match hour.filter(|_| page && telling && text.title.is_some()) {
        Some(hour) => StateText { why: Some(with_day(body.why().filter(|_| text.why.is_some()), hour)), ..text },
        None => text,
    }
}

pub fn nothing<T: Hash + Clone>(family: &'static str, hour: i32, said: &Nothing<'_>, body: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    out.clock(hour);
    let message = said.said.unwrap_or(if said.ranked { NOTHING_RANKED } else { NOTHING_SHOWN });
    let page = crate::natural::page(&cx.styles.frame, (body.width(), body.height()));
    let why = if page { Some(with_day(said.why, hour)) } else { said.why.map(ToString::to_string) };
    let actions: Vec<Action> = said.pick.cloned().map(Action::Pick).into_iter().collect();
    let mut content = std::hash::DefaultHasher::new();
    let finish = |h: &std::hash::DefaultHasher| std::hash::Hasher::finish(h);
    (family, message, &why, &actions, [body.x0, body.y0, body.x1, body.y1].map(f32::to_bits)).hash(&mut content);
    out.group(Key::of((family, "nothing")), Stamp::of(finish(&content)), |out| {
        let state = Body::Empty { reason: crate::body::EmptyReason::Nothing { message: Some(message.to_owned()), why: why.clone().map(crate::body::Why::dated) } };
        let text = StateText { title: Some(message.to_owned()), why, actions, ..StateText::default() };
        marks(&state, &text, body, cx, out);
    });
}

pub const STAMP_ROLE: TypeRole = TypeRole::FigureStrong;

#[derive(Clone, Debug, PartialEq)]
pub struct SlottedDate {
    pub label: String,
    pub parts: Vec<(ShapedText, f32)>,
    pub width: f32,
    texts: Vec<String>,
    slots: Option<(TypeRole, crate::date::SlotWidths)>,
}

pub fn plain_date(label: String, role: TypeRole, cx: &Ctx<'_>) -> SlottedDate {
    let text = cx.shape(&label, role, None);
    let width = text.width;
    SlottedDate { texts: vec![label.clone()], label, parts: vec![(text, 0.0)], width, slots: None }
}

pub fn slotted_date(hour: i32, year: bool, role: TypeRole, cx: &Ctx<'_>, prior: Option<&SlottedDate>) -> SlottedDate {
    let prior = prior.filter(|p| p.slots.is_some_and(|(r, _)| r == role));
    let known: std::cell::RefCell<Vec<(String, ShapedText)>> = std::cell::RefCell::new(prior.map(|p| p.texts.iter().cloned().zip(p.parts.iter().map(|(t, _)| t.clone())).collect()).unwrap_or_default());
    let shaped = |text: &str| {
        if let Some((_, t)) = known.borrow().iter().find(|(k, _)| k == text) {
            return t.clone();
        }
        let t = cx.shape(text, role, None);
        known.borrow_mut().push((text.to_owned(), t.clone()));
        t
    };
    let slots = prior.and_then(|p| p.slots).map_or_else(|| crate::date::SlotWidths::measure(shaped("0 0").width - shaped("00").width, |_, text| shaped(text).width), |(_, s)| s);
    match crate::date::place_slots(hour, year, false, slots, |_, text| shaped(text).width) {
        Some(s) => SlottedDate {
            label: s.parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" "),
            parts: s.parts.iter().map(|p| (shaped(&p.text), p.x)).collect(),
            width: s.width,
            texts: s.parts.into_iter().map(|p| p.text).collect(),
            slots: Some((role, slots)),
        },
        None => {
            let label = crate::date::format_day(hour);
            let text = cx.shape(&label, role, None);
            let width = text.width;
            SlottedDate { texts: vec![label.clone()], label, parts: vec![(text, 0.0)], width, slots: None }
        }
    }
}

pub fn stamp_slots(hour: i32, cx: &Ctx<'_>) -> Option<crate::date::DateSlots> {
    let width = |text: &str| cx.shape(text, STAMP_ROLE, None).width;
    let gap = width("0 0") - width("00");
    crate::date::date_slots(hour, true, true, gap, |_, text| width(text))
}

pub fn date_stamp_band(tokens: &scene_style::Tokens, styles: &scene_style::FamilyStyles) -> f32 {
    let inset = tokens.space.get(SpaceRole::Lg);
    tokens.type_scale.get(STAMP_ROLE).line_height + styles.frame.plate_pad + styles.frame.plate_pad + inset + inset
}

pub fn date_stamp<T: Hash + Clone>(hour: i32, frame: Rect, left: bool, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let label = crate::date::format_date_time(hour);
    let line = cx.ty(STAMP_ROLE).line_height;
    let inset = cx.space(SpaceRole::Lg);
    let slots = stamp_slots(hour, cx);
    let width = slots.as_ref().map_or_else(|| cx.shape(&label, STAMP_ROLE, None).width, |s| s.width).ceil();
    let plate_w = width + f.plate_pad + f.plate_pad;
    let x0 = if left { frame.x0 + inset } else { frame.x1 - inset - plate_w };
    let plate = Rect::new(x0, frame.y1 - inset - line - f.plate_pad - f.plate_pad, x0 + plate_w, frame.y1 - inset).round();
    let key = Key::of("date stamp");
    let ink = cx.ink(f.state_title_ink);
    out.b.rect(key.child("plate"), plate, &RectStyle::fill(cx.ink(f.state_plate)).radius(cx.radius(RadiusRole::Control)));
    let parts = slots.map_or_else(|| vec![crate::date::PlacedPart { part: crate::date::Part::Day, text: label.clone(), x: 0.0 }], |s| s.parts);
    for (i, part) in parts.iter().enumerate() {
        let t = cx.shape(&part.text, STAMP_ROLE, None);
        out.b.text(key.child(("part", i)), Point::new((plate.x0 + f.plate_pad + part.x).round(), baseline(plate.y0 + f.plate_pad, line, &t)), &t, ink);
    }
    out.node(Node::new(key, Role::Status, plate).name(label));
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldLook {
    pub spinner: bool,
    pub dimmed: bool,
}

pub fn held_look(held_for: f32, playing: bool, f: &scene_style::FrameStyle) -> HeldLook {
    let stalled = held_for >= seconds(f.held_dim_ms);
    HeldLook { spinner: if playing { stalled } else { held_for >= seconds(f.held_badge_delay_ms) }, dimmed: !playing && stalled }
}

pub fn opacity(body: &Body, held: HeldLook, cx: &Ctx<'_>) -> f32 {
    match body {
        Body::Held { .. } if held.dimmed => cx.styles.frame.held_opacity,
        _ => 1.0,
    }
}

pub fn said_after(body: &Body, said: bool) -> Option<Body> {
    match body {
        Body::Loading { label, label_shown: false } if said => Some(Body::Loading { label: *label, label_shown: true }),
        _ => None,
    }
}

pub fn busy_dots(area: Rect, cx: &Ctx<'_>) -> Vec<Rect> {
    busy_dots_of(area, &cx.styles.frame)
}

pub fn busy_dots_of(area: Rect, f: &scene_style::FrameStyle) -> Vec<Rect> {
    let n = f.busy_dot_count.max(1);
    let run = f.busy_dot_size * n as f32 + f.busy_dot_gap * (n - 1) as f32;
    let c = area.centre();
    let x0 = (c.x - f32::midpoint(run, 0.0)).round();
    let y0 = (c.y - f32::midpoint(f.busy_dot_size, 0.0)).round();
    (0..n).map(|i| Rect::from_size(x0 + (f.busy_dot_size + f.busy_dot_gap) * i as f32, y0, f.busy_dot_size, f.busy_dot_size)).collect()
}

pub fn busy_dot_radius(dot: Rect) -> f32 {
    dot.width()
}

pub fn busy_phase(i: usize, count: usize) -> f32 {
    i as f32 / count.max(1) as f32
}

pub fn busy<T: Hash + Clone>(area: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let dots = busy_dots(area, cx);
    let ink = cx.ink(f.busy_mark);
    for (i, dot) in dots.iter().enumerate() {
        let key = Key::of(("state", "busy", i));
        out.pulse(Pulse { key, low: f.busy_low_opacity, high: 1.0, period: seconds(f.busy_period_ms), phase: busy_phase(i, dots.len()), only_playing: false });
        out.b.rect(key.child("dot"), *dot, &RectStyle::fill(ink).radius(busy_dot_radius(*dot)));
    }
    out.still();
}

pub fn marks<T: Hash + Clone>(body: &Body, text: &StateText, rect: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    match body {
        Body::Picture | Body::Waiting | Body::Held { .. } => return,
        Body::Loading { .. } | Body::UpdatingAnalytics { .. } if text.title.is_none() => {
            busy(rect, cx, out);
            return;
        }
        _ => {}
    }
    let loading = matches!(body, Body::Loading { .. } | Body::UpdatingAnalytics { .. });
    let failed = matches!(body, Body::Failed { .. });
    let gap = matches!(body, Body::NotRecorded { span: Some(_), .. });
    let strong = failed || matches!(body, Body::Choose { .. } | Body::Blocked { block: crate::body::Block::Choose | crate::body::Block::Gone, .. });

    let kit = &cx.styles.chrome;
    let pad = cx.space(SpaceRole::Lg);
    let page = crate::natural::page(f, (rect.width(), rect.height()));
    let title_role = if page { kit.empty_title_font } else if strong { TypeRole::BodyStrong } else { TypeRole::Body };
    let line = cx.ty(TypeRole::Body).line_height;
    let title_line = cx.ty(title_role).line_height.max(line);
    let width = (f.state_max_width * title_line / line).min(rect.width() - pad - pad).max(0.0);
    let gap_line = f.state_line_gap;
    let title_ink = if strong { f.state_title_ink } else { f.state_quiet_title_ink };
    let titles: Vec<ShapedText> = text.title.as_deref().map(|t| cx.wrap(t, title_role, width)).unwrap_or_default();
    let details: Vec<ShapedText> = text.detail.as_deref().map(|t| cx.wrap(t, TypeRole::Body, width)).unwrap_or_default();
    let whys: Vec<ShapedText> = text.why.as_deref().map(|t| cx.wrap(t, TypeRole::Body, width)).unwrap_or_default();
    let small = metrics::button(kit, Density::Regular, ButtonSize::Small);
    let (btn_pad, btn_gap, btn_h) = (small.pad_x, kit.button_gap, small.height);
    let buttons: Vec<(ShapedText, f32)> = text
        .actions
        .iter()
        .map(|a| {
            let t = cx.shape(a.label(), kit.button_font, None);
            let w = (btn_pad + t.width + btn_pad).ceil();
            (t, w)
        })
        .collect();
    let row_w = buttons.iter().map(|(_, w)| w).sum::<f32>() + buttons.len().saturating_sub(1) as f32 * btn_gap;

    let disc = if failed { f.state_icon_disc + gap_line + gap_line } else if loading { f.busy_dot_size + gap_line } else { 0.0 };
    let lines = titles.len() as f32 * title_line + details.len() as f32 * line + if details.is_empty() || titles.is_empty() { 0.0 } else { gap_line };
    let actions = if buttons.is_empty() { 0.0 } else { cx.space(SpaceRole::Md) + btn_h };
    let said = disc + lines + actions;
    let why_h = whys.len() as f32 * line + if titles.is_empty() && details.is_empty() { 0.0 } else { gap_line };
    let whys = if whys.is_empty() || said + why_h > rect.height() - pad - pad { Vec::new() } else { whys };
    let total = said + if whys.is_empty() { 0.0 } else { why_h };
    let mut y = (rect.centre().y - f32::midpoint(total, 0.0)).round().max(rect.y0);
    let cxm = rect.centre().x;

    if gap {
        out.b.hatch(Key::of(("state", "hatch")), rect, &hatch(cx, cx.radius(RadiusRole::Control)));
        let block_w = width.max(row_w);
        let plate = Rect::new(cxm - f32::midpoint(block_w, 0.0) - f.plate_pad, y - f.plate_pad, cxm + f32::midpoint(block_w, 0.0) + f.plate_pad, y + total + f.plate_pad);
        out.b.rect(Key::of(("state", "plate")), plate.round(), &RectStyle::fill(cx.ink(f.state_plate)).radius(cx.radius(RadiusRole::Control)));
    }

    if failed {
        let d = Rect::from_size((cxm - f32::midpoint(f.state_icon_disc, 0.0)).round(), y, f.state_icon_disc, f.state_icon_disc);
        failure_icon(d, cx, out);
        y = d.y1 + gap_line + gap_line;
    } else if loading {
        busy(Rect::new(rect.x0, y, rect.x1, y + f.busy_dot_size), cx, out);
        y += f.busy_dot_size + gap_line;
    }
    let mut spoken = Vec::new();
    let block_top = y;
    for (i, t) in titles.iter().enumerate() {
        let at = Point::new((cxm - f32::midpoint(t.width, 0.0)).round(), baseline(y, title_line, t));
        out.b.text(Key::of(("state", "title", i)), at, t, cx.ink(title_ink));
        y += title_line;
    }
    spoken.extend(text.title.clone());
    spoken.extend(text.detail.clone());
    let quiet = [("detail", &details, !titles.is_empty()), ("why", &whys, !titles.is_empty() || !details.is_empty())];
    for (name, lines, after) in quiet {
        if after && !lines.is_empty() {
            y += gap_line;
        }
        for (i, t) in lines.iter().enumerate() {
            let x = (cxm - f32::midpoint(t.width, 0.0)).round();
            out.b.text(Key::of(("state", name, i)), Point::new(x, baseline(y, line, t)), t, cx.ink(f.state_detail_ink));
            y += line;
        }
    }
    if let Some(why) = text.why.as_deref() {
        spoken.push(why.to_owned());
    }
    if let Some(why) = text.why.as_deref().filter(|why| whys.is_empty() && text.detail.as_deref() != Some(*why)) {
        let widest = titles.iter().chain(&details).map(|t| t.width).fold(0.0, f32::max);
        let said = Rect::new(cxm - f32::midpoint(widest, 0.0), block_top, cxm + f32::midpoint(widest, 0.0), y.max(block_top + line));
        out.hit_note(Arc::from(why), said.centred(said.width().max(f.hit_target), said.height().max(f.hit_target)));
    }
    let role = if text.alert { Role::Alert } else { Role::Status };
    if !spoken.is_empty() {
        out.node(Node::new(Key::of(("state", "status")), role, rect).name(spoken.join(" ")));
    }

    if !buttons.is_empty() {
        y += cx.space(SpaceRole::Md);
        let mut x = (cxm - f32::midpoint(row_w, 0.0)).round();
        let paint = Paint { c: kit, tokens: cx.tokens, scale: 1.0, opacity: 1.0 };
        for (action, (t, w)) in text.actions.iter().zip(&buttons) {
            let r = Rect::from_size(x, y, *w, btn_h);
            let key = Key::of(("state", "button", action.label()));
            let kind = if action.primary() { Kind::Primary } else { Kind::Secondary };
            let lit = out.lit.as_ref().filter(|lit| lit.action == *action);
            let live = Live { hovered: lit.is_some(), pressed: lit.is_some_and(|lit| lit.pressed), ..Live::default() };
            scene_controls::paint::button(&mut out.b, &paint, key, r, kind, live);
            out.b.text(key.child("label"), Point::new((r.centre().x - f32::midpoint(t.width, 0.0)).round(), baseline(r.y0, r.height(), t)), t, cx.ink(scene_controls::ink(kit, kind)));
            let hit = r.centred(r.width().max(f.hit_target), r.height().max(f.hit_target));
            let hit_key = out.hit_action(action.clone(), hit);
            out.node(Node::new(hit_key, Role::Button, r).name(action.label()));
            x += w + btn_gap;
        }
    }
}

fn failure_icon<T: Hash + Clone>(d: Rect, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let disc = cx.ink(f.state_failure_band).with_alpha(f.state_disc_opacity);
    let ink = cx.ink(f.state_failure_mark);
    let key = Key::of(("state", "icon"));
    out.b.rect(key, d, &RectStyle::fill(disc).radius(d.width()));
    let c = d.centre();
    let t = cx.shape("!", TypeRole::Title, None);
    out.b.text(key.child("mark"), Point::new((c.x - f32::midpoint(t.width, 0.0)).round(), baseline(d.y0, d.height(), &t)), &t, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Ask, Block, Why};

    fn subject() -> crate::body::Subject {
        crate::body::Subject { subject: "wars".into(), things: "wars".into(), loading_label: None, pinned: false }
    }

    #[test]
    fn a_page_sized_state_sentence_names_the_date_it_is_shown_at_once() {
        let hour = 52_000;
        let day = crate::date::format_day(hour);
        let no_war = Body::Blocked { block: Block::NotHere, ask: Ask::titled("No War").because(Why::sentence("United Kingdom has fought in no war up to this hour")) };
        let text = no_war.text(&subject());
        assert_eq!(text.why.as_deref(), Some("United Kingdom has fought in no war up to this hour."), "a sentence alone ends with its full stop");
        assert_eq!(dated(&no_war, text.clone(), Some(hour), true).why, Some(format!("United Kingdom has fought in no war up to this hour \u{b7} {day}")), "an expanded state sentence ends with the date it holds at, in place of its stop");
        assert_eq!(dated(&no_war, text.clone(), Some(hour), false).why, text.why, "a tile keeps its sentence as it was");
        assert_eq!(dated(&no_war, text.clone(), None, true).why, text.why, "with no hour known it says nothing of one");
        assert_eq!(with_day(Some(&Why::dated(format!("Every Country \u{b7} {day}"))), hour), format!("Every Country \u{b7} {day}"), "a scope its view dated at the hour shown keeps the date once");
        assert_eq!(with_day(Some(&Why::phrase(format!("Ended {day}."))), hour), format!("Ended {day}. \u{b7} {day}"), "what a reason says is never read: only its type says it is dated or ends a sentence");
        assert_eq!(with_day(None, hour), day, "a state with no sentence takes the date alone");
        let failed = Body::Failed { failure: crate::body::Failure { reason: Some("Disk".into()), detail: String::new() }, retry: crate::body::Retry::Render };
        assert_eq!(dated(&failed, failed.text(&subject()), Some(hour), true).why, failed.text(&subject()).why, "a failure is not dated");
    }
}
