use std::f32::consts::{FRAC_PI_2, TAU};

use scene_marks::{ClipId, Color, Key, Node, Point, Rect, RectStyle, Role, Tween};
use scene_style::{ColourRole, TypeRole};
use widget_core::art::{art_toned, flag, missing as art_missing};
use widget_core::ctx::{Ctx, baseline};
use widget_core::flag::Tone;
use widget_core::model::Cell;
use widget_core::paint::{band, focus_ring, hatch};
use widget_core::{Format, FormatOptions, Formatted, Out, TextValue, Value};
use widget_models::upgrades::{Branch, Figure, Held, Upgrade, UpgradesModel};

use super::layout::{Latest, Size, UpgradesLayout, UpgradesState, UpgradesTarget};

pub const BRANCHES: &str = "Agency Branches";
pub const LATEST: &str = "Latest Upgrade";
pub const WORK_NOT_RECORDED: &str = "Upgrade In Progress";
pub const NOT_RECORDED: &str = "Not Recorded";

pub fn list_key() -> Key {
    Key::of(("upgrades", "list"))
}

pub fn printed(cell: &Cell, format: &Format) -> Formatted {
    match cell {
        Cell::Value(value) => widget_core::fact::printed(value, format),
        Cell::Text(text) => text_of(text),
        _ => text_of(&TextValue::NotRecorded(widget_core::value::Reason::new("The figure is not recorded").expect("fixed reason"))),
    }
}

pub fn text_of(text: &TextValue) -> Formatted {
    widget_core::format::format_text(text, &FormatOptions { figure: None, compact: false })
}

pub fn count(value: &Value) -> Formatted {
    widget_core::fact::printed(value, &Format::Integer)
}

pub struct Piece {
    pub text: String,
    pub font: TypeRole,
    pub ink: ColourRole,
}

impl Piece {
    pub fn new(text: impl Into<String>, font: TypeRole, ink: ColourRole) -> Self {
        Piece { text: text.into(), font, ink }
    }
}

fn shown(f: &Formatted, font: TypeRole, ink: ColourRole, cx: &Ctx<'_>) -> Piece {
    if f.look.is_missing() {
        Piece::new(&f.drawn, cx.styles.missing.not_applicable_font, cx.styles.missing.not_applicable_ink)
    } else {
        Piece::new(&f.drawn, font, ink)
    }
}

pub fn figure_pieces(fig: &Figure, cx: &Ctx<'_>) -> (Vec<Piece>, bool) {
    let st = &cx.styles.upgrades;
    let value = printed(&fig.value, &fig.format);
    let mut pieces = vec![shown(&value, st.figure_font, st.figure_ink, cx)];
    let mut partial = value.reason.is_some() && !value.look.is_missing();
    if let Some(of) = &fig.of {
        let of = printed(of, &fig.format);
        partial |= of.reason.is_some() && !of.look.is_missing();
        pieces.push(Piece::new(" / ", st.tally_font, st.of_ink));
        pieces.push(if of.look.is_missing() { shown(&of, st.tally_font, st.of_ink, cx) } else { Piece::new(of.drawn, st.tally_font, st.of_ink) });
    }
    (pieces, partial)
}

pub fn width(pieces: &[Piece], cx: &Ctx<'_>) -> f32 {
    pieces.iter().map(|p| cx.text.width(&p.text, &cx.ty(p.font))).sum()
}

fn draw_pieces<T: std::hash::Hash + Clone>(out: &mut Out<T>, key: Key, pieces: &[Piece], x: f32, row: (f32, f32), cx: &Ctx<'_>) -> f32 {
    let mut at = x;
    for (i, p) in pieces.iter().enumerate() {
        let t = cx.shape(&p.text, p.font, None);
        out.b.text(key.child(i), Point::new(at.round(), baseline(row.0, row.1, &t)), &t, cx.ink(p.ink));
        at += t.width;
    }
    at
}

fn put(out: &mut Option<&mut Out<UpgradesTarget>>, key: Key, pieces: &[Piece], x: f32, row: (f32, f32), cx: &Ctx<'_>) -> f32 {
    match out {
        Some(out) => draw_pieces(out, key, pieces, x, row, cx),
        None => x + width(pieces, cx),
    }
}

pub const FACT_STATUS: &str = "status";
pub const FACT_FIGURE: &str = "lead figure";
pub const FACT_LATEST: &str = "latest";
pub const FACT_UPGRADES: &str = "upgrades";

fn said(pieces: &[Piece]) -> String {
    pieces.iter().map(|p| p.text.as_str()).collect()
}

fn partial_dot<T: std::hash::Hash + Clone>(out: &mut Out<T>, key: Key, x: f32, row: (f32, f32), cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.upgrades;
    let cy = row.0 + f32::midpoint(row.1, 0.0);
    let r = f32::midpoint(st.partial_dot, 0.0);
    let left = x + st.partial_dot_gap;
    widget_core::paint::partial_cue(out, key, Rect::new(left, cy - r, left + st.partial_dot, cy + r), cx.ink(st.partial_mark), cx);
    left + st.partial_dot
}

fn circle(rect: Rect) -> f32 {
    f32::midpoint(rect.width().min(rect.height()), 0.0)
}

fn centre(rect: Rect) -> Point {
    Point::new(f32::midpoint(rect.x0, rect.x1), f32::midpoint(rect.y0, rect.y1))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Held,
    Quiet,
    Waking,
    Missing,
}

pub fn state(upgrade: &Upgrade, created: bool) -> State {
    match (&upgrade.held, &upgrade.work) {
        (Held::NotRecorded(_), _) => State::Missing,
        (Held::Levels(levels), _) if created && !levels.is_empty() => State::Held,
        (Held::Levels(_), Some(_)) if created => State::Waking,
        _ => State::Quiet,
    }
}

pub fn medallion<T: std::hash::Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, upgrade: &Upgrade, state: State, cx: &Ctx<'_>) {
    let st = &cx.styles.upgrades;
    let tone = match state {
        State::Held => Tone::FULL,
        State::Quiet => Tone { grey: st.quiet_grey_ratio, opacity: st.quiet_opacity },
        State::Waking => Tone { grey: st.waking_grey_ratio, opacity: st.waking_opacity },
        State::Missing => {
            out.b.hatch(key.child("hatch"), rect, &hatch(cx, circle(rect)));
            Tone { grey: st.quiet_grey_ratio, opacity: st.missing_opacity }
        }
    };
    match upgrade.art.as_ref().filter(|a| !art_missing(a, cx)) {
        Some(a) => art_toned(out, key, rect, a, 0.0, tone, cx),
        None => {
            let r = circle(rect);
            out.b.rect(key.child("placeholder"), rect, &RectStyle::fill(Color::TRANSPARENT).radius(r).stroke(cx.hairline(), cx.ink(st.missing_line)));
        }
    }
}

fn ring<T: std::hash::Hash + Clone>(out: &mut Out<T>, key: Key, art: Rect, fraction: Tween<f32>, l: &UpgradesLayout, cx: &Ctx<'_>) {
    let st = &cx.styles.upgrades;
    let c = centre(art);
    let reach = l.dims.ring(st);
    let half = f32::midpoint(l.dims.ring_stroke, 0.0);
    let radii = ((reach - half).max(0.0), reach + half);
    out.b.sector(key.child("track"), c, radii, (0.0, TAU), 0.0, cx.ink(st.ring_track));
    let start = -FRAC_PI_2;
    let arc = fraction.map(|f| (start, start + TAU * f.clamp(0.0, 1.0)));
    out.b.sector(key.child("arc"), c, radii, arc, 0.0, cx.ink(st.ring_fill));
    let cap = |angle: f32| Point::new(c.x + reach * angle.cos(), c.y + reach * angle.sin());
    let dot = |p: Point| Rect::new(p.x - half, p.y - half, p.x + half, p.y + half);
    if fraction.to > 0.0 || fraction.from > 0.0 {
        out.b.rect(key.child("cap-start"), dot(cap(start)), &RectStyle::fill(cx.ink(st.ring_fill)).radius(half));
        out.b.rect(key.child("cap-end"), dot(cap(arc.to.1)), &RectStyle::fill(cx.ink(st.ring_fill)).radius(half));
    }
}

pub fn level_words(upgrade: &Upgrade) -> Option<String> {
    (upgrade.levels > 1).then(|| format!("{}/{}", count(&super::layout::held_value(upgrade)).drawn, upgrade.levels))
}

fn level<T: std::hash::Hash + Clone>(out: &mut Out<T>, key: Key, art: Rect, upgrade: &Upgrade, state: State, cx: &Ctx<'_>) {
    let st = &cx.styles.upgrades;
    let Some(words) = level_words(upgrade) else { return };
    let ink = match state {
        State::Missing => cx.styles.missing.not_applicable_ink,
        State::Held => st.name_ink,
        State::Quiet | State::Waking => st.quiet_ink,
    };
    let t = cx.shape(&words, st.level_font, None);
    out.b.text(key, Point::new((centre(art).x - f32::midpoint(t.width, 0.0)).round(), baseline(art.y1, st.level_height, &t)), &t, cx.ink(ink));
}

fn owned<T: std::hash::Hash + Clone>(out: &mut Out<T>, key: Key, art: Rect, cx: &Ctx<'_>) {
    let st = &cx.styles.upgrades;
    let d = st.owned_badge;
    let over = d * st.owned_badge_overhang_ratio;
    let badge = Rect::new(art.x1 + over - d, art.y1 + over - d, art.x1 + over, art.y1 + over);
    let fill = cx.ink(st.owned_fill);
    out.b.rect(key.child("disc"), badge, &RectStyle::fill(fill).radius(f32::midpoint(d, 0.0)));
    let inset = d * st.owned_check_inset_ratio;
    let check = widget_core::ctx::readable_on(fill, cx.ink(st.fill_ink_light), cx.ink(st.fill_ink_dark));
    widget_core::icons::draw(out, key.child("check"), Rect::new(badge.x0 + inset, badge.y0 + inset, badge.x1 - inset, badge.y1 - inset), widget_core::icons::Icon::Check, check);
}

pub fn progress_words(upgrade: &Upgrade) -> Option<String> {
    let work = upgrade.work.as_ref()?;
    let percent = work.fraction().map(|f| widget_core::format::format_whole_percent(f64::from(f)));
    let level = work.target().filter(|_| upgrade.levels > 1).map(|n| format!("Level {n}"));
    let parts: Vec<String> = level.into_iter().chain(percent).collect();
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

fn row_pair(top: f32, height: f32, lines: usize, line: f32, gap: f32) -> Vec<(f32, f32)> {
    let total = lines as f32 * line + (lines.saturating_sub(1)) as f32 * gap;
    let start = top + f32::midpoint(height - total, 0.0);
    (0..lines).map(|i| (start + i as f32 * (line + gap), line)).collect()
}

fn lines(st: &scene_style::UpgradesStyle) -> usize {
    usize::try_from(st.name_lines_count).unwrap_or(usize::MAX)
}

fn line_height(font: TypeRole, cx: &Ctx<'_>) -> f32 {
    cx.ty(font).line_height
}

pub fn marks(model: &UpgradesModel, l: &UpgradesLayout, state: &UpgradesState, cx: &Ctx<'_>, out: &mut Out<UpgradesTarget>) {
    let st = &cx.styles.upgrades;
    let tree = &model.tree.0;
    let clip = out.b.clip(l.body);
    out.b.set_clip(clip);
    out.clock(model.hour);
    out.node(Node::new(list_key(), Role::List, l.body).clocked());
    let hover = state.list.pointed(l);
    let focus = state.list.focus.clone().filter(|_| state.list.keyboard && state.list.focused);
    lead(model, l, cx, out);
    let section = l.placed(l.section);
    let head = (section.y0, section.height());
    let k = Key::of(("upgrades", "section"));
    let title = cx.shape(BRANCHES, st.section_font, Some(section.width()));
    out.b.text(k.child("title"), Point::new(section.x0.round(), baseline(head.0, head.1, &title)), &title, cx.ink(st.label_ink));
    if tree.lead.work.is_some() && l.size == Size::Wide {
        let after = section.x0 + title.width + st.kpi_gap;
        let missing = &cx.styles.missing;
        draw_pieces(out, k.child("work"), &[Piece::new(format!("{WORK_NOT_RECORDED} {NOT_RECORDED}"), missing.not_applicable_font, missing.not_applicable_ink)], after, head, cx);
    }
    if let Ok(branches) = &tree.branches {
        let (held, of) = totals(branches);
        let pieces = tally_pieces(&held, &of, cx);
        let w = width(&pieces, cx);
        draw_pieces(out, k.child("tally"), &pieces, section.x1 - w, head, cx);
    }
    out.b.line(k.child("rule"), (Point::new(section.x0, section.y1), Point::new(section.x1, section.y1)), cx.hairline(), cx.ink(st.row_divider));
    match &tree.branches {
        Err(why) => {
            if let Some(rect) = l.refusal {
                let rect = l.placed(rect);
                let said = text_of(&TextValue::NotRecorded(why.clone()));
                let lines = cx.wrap(&said.spoken, cx.styles.missing.not_applicable_font, rect.width());
                let mut y = rect.y0;
                for (i, t) in lines.iter().enumerate() {
                    let h = line_height(cx.styles.missing.not_applicable_font, cx);
                    out.b.text(k.child(("refusal", i)), Point::new(rect.x0.round(), baseline(y, h, t)), t, cx.ink(cx.styles.missing.not_applicable_ink));
                    y += h;
                }
            }
        }
        Ok(branches) => {
            for row in &l.rows {
                let branch = &branches[row.branch];
                branch_row(model, l, (row, branch), (hover.as_ref(), focus.as_ref()), cx, out);
            }
        }
    }
    out.b.set_clip(ClipId::WIDGET);
    widget_core::frame::row_rail(Key::of(("upgrades", "rail")), l.body, l.scroll, l, cx, out);
}

fn totals(branches: &[Branch]) -> (Value, Value) {
    let mut held = 0i128;
    let mut of = 0i128;
    let mut missing = None;
    for u in branches.iter().flat_map(|b| &b.upgrades) {
        of += i128::from(u.levels);
        match &u.held {
            Held::Levels(levels) => held += levels.len() as i128,
            Held::NotRecorded(why) => missing = Some(why.clone()),
        }
    }
    let held = missing.map_or_else(|| Value::known(widget_core::Fixed::integer(held)), Value::NotRecorded);
    (held, Value::known(widget_core::Fixed::integer(of)))
}

pub fn branch_totals(branch: &Branch) -> (Value, Value) {
    totals(std::slice::from_ref(branch))
}

pub fn all_totals(branches: &[Branch]) -> (Value, Value) {
    totals(branches)
}

fn tally_pieces(held: &Value, of: &Value, cx: &Ctx<'_>) -> Vec<Piece> {
    let st = &cx.styles.upgrades;
    let held = count(held);
    vec![shown(&held, st.tally_font, st.figure_ink, cx), Piece::new(" / ", st.tally_font, st.of_ink), Piece::new(count(of).drawn, st.tally_font, st.of_ink)]
}

type Lit<'a> = (Option<&'a UpgradesTarget>, Option<&'a UpgradesTarget>);

fn branch_row(model: &UpgradesModel, l: &UpgradesLayout, (row, branch): (&super::layout::Row, &Branch), (hover, focus): Lit<'_>, cx: &Ctx<'_>, out: &mut Out<UpgradesTarget>) {
    let st = &cx.styles.upgrades;
    let created = model.tree.0.lead.status.is_none();
    let k = Key::of(("upgrades", "branch", &*branch.key));
    let off = l.offset();
    let label = row.label.translate(0.0, off);
    let target = UpgradesTarget::Branch(branch.key.clone());
    if hover == Some(&target) {
        band(out, k.child("hover"), label, st.hover_band, cx);
    }
    if focus == Some(&target) {
        focus_ring(out, k.child("focus"), label, cx);
    }
    let (held, of) = branch_totals(branch);
    let name = text_of(&branch.name).drawn;
    let name_h = line_height(st.branch_font, cx);
    let tally_h = line_height(st.tally_font, cx);
    match l.size {
        Size::Wide => {
            let lines = row_pair(label.y0, label.height(), lines(st), name_h.max(tally_h), cx.styles.upgrades.lead_line_gap);
            let t = cx.fit_label(&name, st.branch_font, label.width());
            out.b.text(k.child("name"), Point::new(label.x0.round(), baseline(lines[0].0, lines[0].1, &t)), &t, cx.ink(st.name_ink));
            draw_pieces(out, k.child("tally"), &tally_pieces(&held, &of, cx), label.x0, lines[1], cx);
        }
        Size::Standard | Size::Compact => {
            let lines = cx.wrap_clamped(&name, st.branch_font, label.width(), lines(st));
            let rows = row_pair(label.y0, label.height(), lines.len().max(1), name_h, 0.0);
            for (i, (t, at)) in lines.iter().zip(rows).enumerate() {
                out.b.text(k.child(("name", i)), Point::new(label.x0.round(), baseline(at.0, at.1, t)), t, cx.ink(st.name_ink));
            }
            if let Some(tally) = row.tally {
                let tally = tally.translate(0.0, off);
                let pieces = tally_pieces(&held, &of, cx);
                draw_pieces(out, k.child("tally"), &pieces, tally.x1 - width(&pieces, cx), (tally.y0, tally.height()), cx);
            }
        }
    }
    out.area(target, label);
    out.b.node_in(Node::new(k.child("node"), Role::ListItem, label).name(name).value(format!("{} / {}", count(&held).drawn, count(&of).drawn), count(&held).spoken), list_key());
    for slot in &row.slots {
        let upgrade = &branch.upgrades[slot.upgrade];
        let target = UpgradesTarget::Upgrade(branch.key.clone(), upgrade.key.clone());
        let uk = k.child(("upgrade", &*upgrade.key));
        let hit = slot.hit.translate(0.0, off);
        let art = slot.art.translate(0.0, off);
        if hover == Some(&target) {
            band(out, uk.child("hover"), hit, st.hover_band, cx);
        }
        if focus == Some(&target) {
            focus_ring(out, uk.child("focus"), hit, cx);
        }
        let shown_state = state(upgrade, created);
        medallion(out, uk.child("art"), art, upgrade, shown_state, cx);
        let fraction = upgrade.work.as_ref().filter(|_| created).and_then(|w| w.fraction()).map(|now| Tween::new(now, l.next.unwrap_or(now).max(now)));
        if let Some(f) = fraction {
            ring(out, uk.child("ring"), art, f, l, cx);
        }
        level(out, uk.child("level"), art, upgrade, shown_state, cx);
        if shown_state == State::Held {
            owned(out, uk.child("owned"), art, cx);
        }
        if l.size == Size::Wide {
            let (x0, x1) = slot.name;
            let name = text_of(&upgrade.name).drawn;
            let ink = if matches!(shown_state, State::Held) { st.name_ink } else { st.quiet_ink };
            let band = (hit.y0, hit.height());
            let h = line_height(st.name_font, cx);
            match progress_words(upgrade).filter(|_| created) {
                Some(words) => {
                    let at = row_pair(band.0, band.1, lines(st), h, 0.0);
                    let t = cx.fit_label(&name, st.name_font, x1 - x0);
                    out.b.text(uk.child("name"), Point::new(x0.round(), baseline(at[0].0, at[0].1, &t)), &t, cx.ink(ink));
                    let p = cx.fit_label(&words, st.progress_font, x1 - x0);
                    out.b.text(uk.child("progress"), Point::new(x0.round(), baseline(at[1].0, at[1].1, &p)), &p, cx.ink(st.progress_ink));
                }
                None => {
                    let lines = cx.wrap_clamped(&name, st.name_font, x1 - x0, lines(st));
                    let at = row_pair(band.0, band.1, lines.len().max(1), h, 0.0);
                    for (i, (t, a)) in lines.iter().zip(at).enumerate() {
                        out.b.text(uk.child(("name", i)), Point::new(x0.round(), baseline(a.0, a.1, t)), t, cx.ink(ink));
                    }
                }
            }
        }
        out.area(target, hit);
        let words = progress_words(upgrade).unwrap_or_default();
        let held_words = count(&super::layout::held_value(upgrade));
        out.b.node_in(Node::new(uk.child("node"), Role::ListItem, hit).name(text_of(&upgrade.name).drawn).value(format!("{} / {} {words}", held_words.drawn, upgrade.levels), held_words.spoken), list_key());
    }
    if row.branch + 1 < l.rows.len() {
        let y = row.top + row.height + off;
        out.b.line(k.child("divider"), (Point::new(l.x.0, y), Point::new(l.x.1, y)), cx.hairline(), cx.ink(st.row_divider));
    }
}

fn lead(model: &UpgradesModel, l: &UpgradesLayout, cx: &Ctx<'_>, out: &mut Out<UpgradesTarget>) {
    let st = &cx.styles.upgrades;
    let lead = &model.tree.0.lead;
    let rect = l.placed(l.lead);
    let k = Key::of(("upgrades", "lead"));
    let (fw, fh) = l.dims.flag;
    let fy = rect.y0 + f32::midpoint(rect.height() - fh, 0.0);
    let flag_rect = Rect::new(rect.x0, fy, rect.x0 + fw, fy + fh);
    if let Some(art) = &lead.flag {
        flag(out, k.child("flag"), flag_rect, art, cx);
    }
    let text_x = flag_rect.x1 + st.flag_gap;
    right_side(model, l.size, l.latest, rect, cx, Some(out));
    let head = &l.lead_text;
    let room = head.room;
    let name = text_of(&lead.name).drawn;
    let name_h = line_height(st.lead_font, cx);
    let sub_h = line_height(st.sub_font, cx);
    match &head.sub {
        None => out.b.text(k.child("name"), Point::new(text_x.round(), baseline(rect.y0, rect.height(), &head.name)), &head.name, cx.ink(st.name_ink)),
        Some(s) => {
            let lines = row_pair(rect.y0, rect.height(), lines(st), name_h.max(sub_h), st.lead_line_gap);
            out.b.text(k.child("name"), Point::new(text_x.round(), baseline(lines[0].0, lines[0].1, &head.name)), &head.name, cx.ink(st.name_ink));
            out.b.text(k.child("sub"), Point::new(text_x.round(), baseline(lines[1].0, lines[1].1, s)), s, cx.ink(st.sub_ink));
        }
    }
    let hit = Rect::new(rect.x0, rect.y0, (text_x + room).max(rect.x0), rect.y1);
    out.area(UpgradesTarget::Lead, hit);
    out.b.node_in(Node::new(k.child("node"), Role::ListItem, hit).name(name).value(text_of(&lead.sub).drawn, text_of(&lead.sub).spoken), list_key());
}

fn status_pieces(status: &TextValue, cx: &Ctx<'_>) -> Vec<Piece> {
    let st = &cx.styles.upgrades;
    vec![Piece::new(text_of(status).drawn, st.figure_font, st.quiet_ink)]
}

pub struct RightSide {
    pub left: f32,
    pub said: widget_core::tooltip::Seen,
}

pub fn right_side(model: &UpgradesModel, size: Size, latest: Option<Latest>, rect: Rect, cx: &Ctx<'_>, mut out: Option<&mut Out<UpgradesTarget>>) -> RightSide {
    let st = &cx.styles.upgrades;
    let lead = &model.tree.0.lead;
    let k = Key::of(("upgrades", "lead", "figures"));
    let full = (rect.y0, rect.height());
    if let Some(status) = &lead.status {
        let pieces = status_pieces(status, cx);
        let x = rect.x1 - width(&pieces, cx);
        put(&mut out, k.child("status"), &pieces, x, full, cx);
        return RightSide { left: x, said: widget_core::tooltip::Seen::new().with(widget_core::tooltip::Of::field(FACT_STATUS), said(&pieces)) };
    }
    match size {
        Size::Compact => {
            let Some(fig) = lead.figures.iter().find(|f| f.compact) else { return RightSide { left: rect.x1, said: widget_core::tooltip::Seen::new() } };
            let (mut pieces, partial) = figure_pieces(fig, cx);
            let shown = widget_core::tooltip::Seen::new().with(widget_core::tooltip::Of::field(FACT_FIGURE).part(fig.label.to_string()), said(&pieces));
            pieces.push(Piece::new(format!(" {}", fig.label), st.label_font, st.label_ink));
            let dot = if partial { st.partial_dot_gap + st.partial_dot } else { 0.0 };
            let x = rect.x1 - width(&pieces, cx) - dot;
            let end = put(&mut out, k.child("compact"), &pieces, x, full, cx);
            if partial && let Some(out) = out.as_deref_mut() {
                partial_dot(out, k.child("compact-dot"), end, full, cx);
            }
            RightSide { left: x, said: shown }
        }
        Size::Standard => {
            let lines = row_pair(rect.y0, rect.height(), lead.figures.len().max(1), line_height(st.figure_font, cx), st.lead_line_gap);
            let mut side = RightSide { left: rect.x1, said: widget_core::tooltip::Seen::new() };
            for (i, (fig, at)) in lead.figures.iter().zip(lines).enumerate() {
                let (mut pieces, partial) = figure_pieces(fig, cx);
                side.said.shows(widget_core::tooltip::Of::field(FACT_FIGURE).part(fig.label.to_string()), said(&pieces));
                pieces.push(Piece::new(format!(" {}", fig.label), st.label_font, st.label_ink));
                let dot = if partial { st.partial_dot_gap + st.partial_dot } else { 0.0 };
                let x = rect.x1 - width(&pieces, cx) - dot;
                let end = put(&mut out, k.child(("figure", i)), &pieces, x, at, cx);
                if partial && let Some(out) = out.as_deref_mut() {
                    partial_dot(out, k.child(("dot", i)), end, at, cx);
                }
                side.left = side.left.min(x);
            }
            side
        }
        Size::Wide => wide_kpis(model, latest, rect, cx, out),
    }
}

pub fn latest_words(upgrade: &Upgrade, level: usize) -> Option<(String, bool)> {
    let Held::Levels(levels) = &upgrade.held else { return None };
    let reached = levels.get(level)?;
    let hour = reached.measured().and_then(|h| i32::try_from(h.trunc()).ok())?;
    let day = widget_core::date::format_day(hour);
    let partial = matches!(reached, Value::Partial { .. });
    let day = if partial { format!("By {day}") } else { day };
    Some(if upgrade.levels > 1 { (format!("Level {} \u{b7} {day}", level + 1), partial) } else { (day, partial) })
}

fn wide_kpis(model: &UpgradesModel, latest: Option<Latest>, rect: Rect, cx: &Ctx<'_>, mut out: Option<&mut Out<UpgradesTarget>>) -> RightSide {
    let st = &cx.styles.upgrades;
    let lead = &model.tree.0.lead;
    let k = Key::of(("upgrades", "lead", "kpis"));
    let label_h = line_height(st.label_font, cx);
    let figure_h = line_height(st.figure_font, cx);
    let lines = row_pair(rect.y0, rect.height(), lines(st), label_h.max(figure_h), st.kpi_label_gap);
    let latest = latest.and_then(|at| {
        let branches = model.tree.0.branches.as_ref().ok()?;
        let upgrade = &branches[at.branch].upgrades[at.upgrade];
        Some((upgrade, latest_words(upgrade, at.level)?))
    });
    let mut blocks: Vec<(String, Vec<Piece>, bool, f32)> = Vec::new();
    for fig in &lead.figures {
        let (pieces, partial) = figure_pieces(fig, cx);
        let w = width(&pieces, cx).max(cx.text.width(&fig.label, &cx.ty(st.label_font))) + if partial { st.partial_dot_gap + st.partial_dot } else { 0.0 };
        blocks.push((fig.label.to_string(), pieces, partial, w));
    }
    let mut side = RightSide { left: rect.x1, said: widget_core::tooltip::Seen::new() };
    let mut x = rect.x1;
    if let Some((upgrade, (words, partial))) = &latest {
        let name = text_of(&upgrade.name).drawn;
        side.said.shows(widget_core::tooltip::Of::field(FACT_LATEST), name.clone());
        let pieces = vec![Piece::new(name, st.figure_font, st.name_ink), Piece::new(format!("  {words}"), st.tally_font, st.label_ink)];
        let w = st.kpi_art + st.kpi_art_gap + width(&pieces, cx) + if *partial { st.partial_dot_gap + st.partial_dot } else { 0.0 };
        let left = x - w;
        if let Some(out) = out.as_deref_mut() {
            let label = cx.shape(LATEST, st.label_font, None);
            out.b.text(k.child("latest-label"), Point::new(left.round(), baseline(lines[0].0, lines[0].1, &label)), &label, cx.ink(st.label_ink));
            let cy = lines[1].0 + f32::midpoint(lines[1].1, 0.0);
            let art = Rect::new(left, cy - f32::midpoint(st.kpi_art, 0.0), left + st.kpi_art, cy + f32::midpoint(st.kpi_art, 0.0));
            medallion(out, k.child("latest-art"), art, upgrade, State::Held, cx);
            let end = draw_pieces(out, k.child("latest"), &pieces, art.x1 + st.kpi_art_gap, lines[1], cx);
            if *partial {
                partial_dot(out, k.child("latest-dot"), end, lines[1], cx);
            }
            out.area(UpgradesTarget::Latest, Rect::new(left, rect.y0, x, rect.y1));
        }
        x = left - st.kpi_gap;
        if let Some(out) = out.as_deref_mut() {
            out.b.line(k.child("latest-rule"), (Point::new(x, rect.y0 + f32::midpoint(label_h, 0.0)), Point::new(x, rect.y1 - f32::midpoint(label_h, 0.0))), cx.hairline(), cx.ink(st.kpi_divider));
        }
        x -= st.kpi_gap;
    }
    for (i, (label, pieces, partial, w)) in blocks.iter().enumerate().rev() {
        let left = x - w;
        side.said.shows(widget_core::tooltip::Of::field(FACT_FIGURE).part(label.clone()), said(pieces));
        if let Some(out) = out.as_deref_mut() {
            let t = cx.shape(label, st.label_font, None);
            out.b.text(k.child(("label", i)), Point::new(left.round(), baseline(lines[0].0, lines[0].1, &t)), &t, cx.ink(st.label_ink));
            let end = draw_pieces(out, k.child(("figure", i)), pieces, left, lines[1], cx);
            if *partial {
                partial_dot(out, k.child(("dot", i)), end, lines[1], cx);
            }
        }
        x = left - st.kpi_gap;
        if i > 0 && let Some(out) = out.as_deref_mut() {
            out.b.line(k.child(("rule", i)), (Point::new(x, rect.y0 + f32::midpoint(label_h, 0.0)), Point::new(x, rect.y1 - f32::midpoint(label_h, 0.0))), cx.hairline(), cx.ink(st.kpi_divider));
        }
        x -= st.kpi_gap;
    }
    side.left = x + st.kpi_gap;
    side
}
