use scene_marks::{ClipId, Color, Key, Node, Point, Rect, RectStyle, Role, SlotId};
use scene_style::{RadiusRole, TypeRole};
use widget_core::art::art;
use widget_core::body::{Body, EmptyReason, Refusal, StateText};
use widget_core::ctx::{Ctx, baseline};
use widget_core::family::Skeleton;
use widget_core::out::{Moving, Out};
use widget_core::paint::{band, focus_ring, hatch};

use crate::layout::{CELL, Mark, Placed, PlacedKind, ROW, TableLayout, TableState, TableTarget};
use crate::model::TableModel;

const TOP_EMPTY: &str = "No country is above zero at this date.";
const TABLE_EMPTY: &str = "Nothing to show at this date.";

fn empty_state(model: &TableModel) -> (Body, StateText) {
    let spec = model.spec();
    if let Some(reason) = &spec.refused {
        let refusal = Refusal {
            subject: spec.title.as_ref().map(ToString::to_string),
            cause: None,
            reason: reason.to_string(),
            detail: reason.to_string(),
        };
        let title = spec.title.as_ref().map_or_else(|| "Refused".to_owned(), |t| format!("{t} refused"));
        let text = StateText { title: Some(title), detail: Some(reason.to_string()), ..StateText::default() };
        return (Body::Refused { refusal }, text);
    }
    if let Some(e) = &spec.empty
        && e.unavailable
    {
        let text = StateText {
            title: Some(e.message.to_string()),
            detail: e.detail.as_ref().map(ToString::to_string),
            ..StateText::default()
        };
        return (Body::NotApplicable { reason: e.message.to_string() }, text);
    }
    let message = match &spec.empty {
        Some(e) => e.message.to_string(),
        None if !model.is_empty() => TOP_EMPTY.to_owned(),
        None => TABLE_EMPTY.to_owned(),
    };
    let detail = spec.empty.as_ref().and_then(|e| e.detail.as_ref().map(ToString::to_string));
    let partial = detail.is_some() || !spec.warnings.is_empty();
    let body = Body::Empty { reason: EmptyReason::Nothing { message: Some(message.clone()), partial } };
    let text = StateText { title: Some(message), detail, ..StateText::default() };
    (body, text)
}

fn emit(out: &mut Out<TableTarget>, key: Key, m: &Mark, cx: &Ctx<'_>) {
    match m {
        Mark::Band { rect, role } => band(out, key, *rect, *role, cx),
        Mark::Fill { rect, colour, radius } => out.b.rect(key, *rect, &RectStyle::fill(*colour).radius(*radius)),
        Mark::Ring { rect, colour, width, radius } => out.b.rect(key, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(*radius).stroke(*width, *colour)),
        Mark::Focus { rect } => focus_ring(out, key, *rect, cx),
        Mark::Rule { rect, role } => out.b.rect(key, *rect, &RectStyle::fill(cx.ink(*role))),
        Mark::Hatch { rect } => out.b.hatch(key, *rect, &hatch(cx, cx.radius(RadiusRole::Mark))),
        Mark::Art { rect, art: a, radius } => {
            if a.handle.is_empty() {
                out.b.rect(key, *rect, &RectStyle::fill(cx.ink(cx.styles.frame.art_band)).radius(*radius));
                let label = cx.shape(&a.short, TypeRole::Micro, Some(rect.width()));
                if !label.truncated {
                    let x = (rect.centre().x - f32::midpoint(label.width, 0.0)).round();
                    out.b.text(key.child("short"), Point::new(x, baseline(rect.y0, rect.height(), &label)), &label, cx.ink(cx.styles.frame.art_label_ink));
                }
            } else {
                art(out, key, *rect, a, *radius, cx);
            }
        }
        Mark::Line { from, to, width, colour } => out.b.line(key, (*from, *to), *width, *colour),
        Mark::Text { origin, text, ink } => out.b.text(key, *origin, text, *ink),
        Mark::Shown { .. } => {}
    }
}

struct Keys {
    base: Key,
    last: u16,
    n: u32,
}

impl Keys {
    fn next(&mut self, tag: u16, kind: &'static str) -> Key {
        if tag != self.last {
            self.last = tag;
            self.n = 0;
        }
        self.n += 1;
        self.base.child((tag, kind, self.n))
    }
}

fn table_key() -> Key {
    Key::of(("table", "node"))
}

fn kind_of(m: &Mark) -> &'static str {
    match m {
        Mark::Band { .. } => "band",
        Mark::Fill { .. } => "fill",
        Mark::Ring { .. } => "ring",
        Mark::Focus { .. } => "focus",
        Mark::Rule { .. } => "rule",
        Mark::Hatch { .. } => "hatch",
        Mark::Art { .. } => "art",
        Mark::Line { .. } => "line",
        Mark::Text { .. } => "text",
        Mark::Shown { .. } => "shown",
    }
}

pub fn marks(model: &TableModel, l: &TableLayout, _state: &TableState, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let spec = model.spec();
    if l.nav.is_empty() && l.notice.is_none() {
        out.clock(model.hour);
        widget_core::states::warning_marks("table", &l.warnings, &spec.warnings, None, cx, out);
        let top = l.warnings.last().map_or(l.body.y0, |(r, _)| r.y1);
        let rect = Rect::new(l.body.x0, top, l.body.x1, l.body.y1);
        let (body, text) = empty_state(model);
        widget_core::states::marks(&body, &text, Skeleton::Rows, rect, cx, out);
        return;
    }
    let rows_bottom = l.rows_top + l.viewport;
    let table_rect = Rect::new(l.body.x0, l.head.map_or(l.rows_top, |h| h.y0), l.body.x1, rows_bottom);
    let title = spec.title.as_deref().unwrap_or("Table");
    out.clock(model.hour);
    let mut table = Node::new(table_key(), Role::Table, table_rect).name(title).clocked();
    if let Some(why) = l.order.unranked.as_deref().filter(|_| l.fit.rank_w > 0.0) {
        table = table.value(String::new(), why);
    }
    out.node(table);
    let head_clips: Vec<(Rect, Rect)> = match l.head {
        Some(h) => l.panes.iter().map(|p| (Rect::new(p.x, h.y0, p.x + p.width, h.y1), Rect::new(p.x + l.fit.pinned_w, h.y0, p.x + p.width, h.y1))).collect(),
        None => Vec::new(),
    };
    for &(fixed, moving) in &head_clips {
        out.b.clip(fixed);
        out.b.clip(moving);
    }
    let body = Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom);
    let clip = out.b.clip(body);
    let pinned: Vec<Rect> = l.panes.iter().map(|p| Rect::new(p.x, l.rows_top, p.x + p.width, rows_bottom)).collect();
    let scrolled: Vec<Rect> = l.panes.iter().map(|p| Rect::new(p.x + l.fit.pinned_w, l.rows_top, p.x + p.width, rows_bottom)).collect();
    for &r in pinned.iter().chain(&scrolled) {
        out.b.clip(r);
    }
    out.group(Key::of(("table", "chrome")), l.chrome, |out| chrome(model, l, &head_clips, cx, out));

    let offset = l.rows_top - l.scroll;
    let mut paint: Vec<usize> = (0..l.placed.len()).collect();
    paint.sort_by_key(|&i| {
        let p = &l.placed[i];
        (p.pane, p.row.map_or((1, p.line), |r| (0, r)))
    });
    let mut slots = vec![SlotId::NONE; l.placed.len()];
    for i in paint {
        let p = &l.placed[i];
        let base = Key::of(("table", "line", &p.id));
        let opacity = if p.ghost { 0.0 } else { 1.0 };
        slots[i] = out.moving(Moving { key: base, x: 0.0, y: p.top, offset, glide: l.sort.is_some(), axis: None, opacity });
        let (fixed, moving) = (pinned.get(p.pane).copied().unwrap_or(body), scrolled.get(p.pane).copied().unwrap_or(body));
        out.group(base.child("group"), p.stamp, |out| row(p, base, fixed, moving, cx, out));
    }
    out.b.set_clip(clip);
    for (p, &slot) in l.placed.iter().zip(&slots).filter(|(p, _)| !p.ghost) {
        let base = Key::of(("table", "line", &p.id));
        out.b.set_slot(slot);
        out.group(base.child("nodes"), p.stamp, |out| nodes(l, p, base, out));
    }
    out.b.set_clip(ClipId::WIDGET);
    out.still();
}

fn chrome(model: &TableModel, l: &TableLayout, head_clips: &[(Rect, Rect)], cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let st = &cx.styles.table;
    let spec = model.spec();
    widget_core::states::warning_marks("table", &l.warnings, &spec.warnings, Some(table_key()), cx, out);
    if let Some((r, text, name)) = &l.notice {
        let key = Key::of(("table", "notice"));
        let band = Rect::new(r.x0 + st.row_margin_x, r.y0 + cx.hairline(), r.x1 - st.row_margin_x, r.y1 - cx.hairline());
        out.b.hatch(key.child("hatch"), band, &hatch(cx, cx.radius(RadiusRole::Mark)));
        out.b.text(key, Point::new((band.x0 + st.cell_pad_x).round(), baseline(r.y0, r.height(), text)), text, cx.ink(st.missing_ink));
        out.b.node_in(Node::new(key, Role::Status, *r).name(name.clone()), table_key());
    }

    let title_top = crate::layout::titles_top(l) - if l.panes.iter().any(|p| p.title.is_some()) { st.pane_title_height } else { 0.0 };
    for p in &l.panes {
        if let Some((text, flag, ink)) = &p.title {
            let row = (title_top, st.pane_title_height);
            let mut x = p.x;
            if let Some(f) = flag {
                let r = Rect::from_size(x, (title_top + f32::midpoint(row.1, -st.flag_h)).round(), st.flag_w, st.flag_h);
                art(out, Key::of(("table", "pane-flag", p.index)), r, f, cx.radius(RadiusRole::Mark), cx);
                x += st.flag_w + st.flag_gap;
            }
            let key = Key::of(("table", "pane-title", p.index));
            out.b.text(key, Point::new(x.round(), baseline(row.0, row.1, text)), text, *ink);
            let name: String = spec.panes.get(p.index).map_or_else(String::new, |pane| crate::cells::name_of(&pane.title).spoken);
            out.b.node_in(Node::new(key, Role::Label, Rect::new(p.x, row.0, p.x + p.width, row.0 + row.1)).name(name), table_key());
        }
    }

    if let Some(h) = l.head {
        for (i, head) in l.heads.iter().enumerate() {
            let pane = i / l.fit.cols.len().max(1);
            let clip = head_clips.get(pane).map_or(ClipId::WIDGET, |&(fixed, moving)| out.b.clip(if head.scrolled { moving } else { fixed }));
            out.b.set_clip(clip);
            let key = Key::of(("table", "head", pane, head.column));
            if let Some((ux, ut)) = &head.unit {
                let top_h = cx.ty(st.head_font).line_height;
                let sub_h = cx.ty(TypeRole::Label).line_height;
                let block_y = (h.y0 + f32::midpoint(h.height(), -(top_h + sub_h))).round().max(h.y0);
                out.b.text(key, Point::new(head.x, baseline(block_y, top_h, &head.text)), &head.text, head.ink);
                out.b.text(key.child("unit"), Point::new(*ux, baseline(block_y + top_h, sub_h, ut)), ut, cx.ink(st.secondary_ink));
            } else {
                out.b.text(key, Point::new(head.x, baseline(h.y0, h.height(), &head.text)), &head.text, head.ink);
            }
            if let Some(d) = head.sorted {
                let s = st.chevron_size;
                let ax = (head.x - f32::midpoint(st.sort_arrow_width, 0.0)).round();
                let my = f32::midpoint(h.y0, h.y1);
                let down = d == widget_core::value::Direction::Descending;
                let reach = s + f32::midpoint(s, 0.0);
                let (tip, tail) = if down { (my + reach, my - reach) } else { (my - reach, my + reach) };
                let back = if down { tip - s } else { tip + s };
                let w = cx.hairline() + f32::midpoint(cx.hairline(), 0.0);
                let ink = cx.ink(st.accent_mark);
                out.b.line(key.child("arrow-shaft"), (Point::new(ax, tail), Point::new(ax, tip)), w, ink);
                out.b.line(key.child("arrow-a"), (Point::new(ax - s, back), Point::new(ax, tip)), w, ink);
                out.b.line(key.child("arrow-b"), (Point::new(ax, tip), Point::new(ax + s, back)), w, ink);
            }
            if let Some(r) = head.hatch {
                out.b.hatch(key.child("hatch"), r, &hatch(cx, cx.radius(RadiusRole::Mark)));
            }
            for (k, (x, t)) in head.parts.iter().enumerate() {
                out.b.text(key.child(("part", k)), Point::new(*x, h.y1 - t.descent - cx.hairline()), t, cx.ink(st.tertiary_ink));
            }
            out.area(TableTarget::Head(model.columns()[head.column].key.clone()), head.rect);
            let look = model.look(head.column);
            let label = match crate::layout::head_unit(&model.columns()[head.column].label, look.unit.as_deref()) {
                Some(u) => format!("{} {u}", model.columns()[head.column].label),
                None => model.columns()[head.column].label.to_string(),
            };
            let sort = match head.sorted {
                Some(widget_core::value::Direction::Ascending) => "sorted ascending",
                Some(widget_core::value::Direction::Descending) => "sorted descending",
                None if head.sortable => "sortable",
                None => "",
            };
            let mut said: Vec<String> = Vec::new();
            if let Some(r) = &look.missing {
                said.push(format!("not recorded: {r}"));
            } else if let Some(r) = &look.partial {
                said.push(format!("partial: {r}"));
            }
            if let Some(crate::model::HeadGroup::Parts(parts)) = &look.head {
                for part in parts.iter() {
                    match &part.missing {
                        Some(r) => said.push(format!("{} not recorded: {r}", part.label)),
                        None => said.push(part.label.to_string()),
                    }
                }
            }
            if !sort.is_empty() {
                said.push(sort.to_owned());
            }
            let mut node = Node::new(key, Role::ColumnHeader, head.rect).name(label);
            if !said.is_empty() {
                node = node.value(String::new(), said.join("; "));
            }
            out.b.node_in(node, table_key());
        }
        out.b.set_clip(ClipId::WIDGET);
        out.b.rect(Key::of(("table", "head-rule")), Rect::new(h.x0, h.y1 - cx.hairline(), h.x1, h.y1), &RectStyle::fill(cx.ink(st.head_rule)));
    }

    if let Some((r, t)) = &l.end_note {
        let key = Key::of(("table", "end-note"));
        out.b.text(key, Point::new(r.x0, baseline(r.y0, r.height(), t)), t, cx.ink(st.secondary_ink));
        out.b.node_in(Node::new(key, Role::Label, *r).name(spec.end_note.as_deref().unwrap_or_default()), table_key());
    }
}

fn row(p: &Placed, base: Key, fixed: Rect, moving: Rect, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let (clip, scrolled) = (out.b.clip(fixed), out.b.clip(moving));
    let mut keys = Keys { base, last: ROW, n: 0 };
    for text in [false, true] {
        for pinned in [true, false] {
            out.b.set_clip(if pinned { clip } else { scrolled });
            let own = if pinned { &p.marks } else { &p.scrolled };
            for (tag, m) in own.iter().filter(|(_, m)| !m.is_shown() && m.is_text() == text) {
                let k = keys.next(*tag, kind_of(m));
                emit(out, k, m, cx);
            }
            for c in p.outs.iter().filter(|c| c.pinned == pinned) {
                let tag = u16::try_from(c.column).unwrap_or(CELL);
                for m in c.marks.iter().filter(|m| !m.is_shown() && m.is_text() == text) {
                    let k = keys.next(tag, kind_of(m));
                    emit(out, k, m, cx);
                }
            }
        }
    }
    out.b.set_clip(clip);
    if p.ghost {
        return;
    }
    for (target, rect) in &p.areas {
        out.area(target.clone(), *rect);
    }
    for c in &p.outs {
        out.b.set_clip(if c.pinned { clip } else { scrolled });
        for (target, rect) in &c.areas {
            out.area(target.clone(), *rect);
        }
    }
}

fn nodes(l: &TableLayout, p: &Placed, base: Key, out: &mut Out<TableTarget>) {
    let rect = Rect::new(l.panes[p.pane].x, 0.0, l.panes[p.pane].x + l.panes[p.pane].width, p.height);
    let node_key = base.child("node");
    let mut node = Node::new(node_key, Role::Row, rect).name(p.name.clone());
    if let Some(h) = p.hour {
        node = node.hour(h);
    }
    match p.kind {
        PlacedKind::Row => {
            let mut parts = Vec::new();
            if p.rank > 0 && l.fit.rank_w > 0.0 {
                parts.push(format!("rank {}", p.rank));
                if let Some(next) = p.cx.as_ref().and_then(|c| c.next_rank).filter(|&n| n > 0 && n != p.rank) {
                    let by = p.rank.abs_diff(next);
                    parts.push(format!("{} {by} by the next reading", if next < p.rank { "up" } else { "down" }));
                }
            }
            if p.level > 1 {
                parts.push(format!("level {}", p.level));
            }
            match p.open {
                Some(true) => parts.push("expanded".to_owned()),
                Some(false) => parts.push("collapsed".to_owned()),
                None => {}
            }
            let printed = if p.rank > 0 && l.fit.rank_w > 0.0 { p.rank.to_string() } else { String::new() };
            node = node.value(printed, parts.join("; "));
        }
        PlacedKind::Group => node = Node { role: Role::Group, ..node },
        PlacedKind::Gap => node = Node { role: Role::Status, ..node },
    }
    let id = out.b.node_in(node, table_key());
    for c in p.cells() {
        let key = base.child(("cell-node", c.column));
        out.node(Node::new(key, Role::Cell, c.rect).parent(id).name(c.label.clone()).value(c.printed.clone(), c.spoken.clone()));
    }
}
