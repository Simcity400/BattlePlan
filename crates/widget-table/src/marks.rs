
use scene_marks::{ClipId, Color, Grid, Key, Node, Point, Rect, RectStyle, Role, SlotId};
use scene_style::{RadiusRole, TypeRole};
use widget_core::art::{art, art_alone};
use widget_core::body::{Body, Refusal, StateText};
use widget_core::ctx::{Ctx, baseline};
use widget_core::out::{Eased, Moving, Out, Ranked};
use widget_core::paint::{band, drawn_stamp, focus_ring, hatch, rank_cues, rect_bits};
use widget_core::states::{Nothing, nothing};

use crate::layout::{CELL, GAP, Mark, Placed, PlacedKind, RANK, ROW, TableLayout, TableState, TableTarget};
use crate::model::TableModel;

fn withheld_state(model: &TableModel) -> Option<(Body, StateText)> {
    let spec = model.spec();
    let reason = spec.refused.as_ref()?;
    widget_core::missing::met(reason, None, Some(model.hour));
    let body = Body::Refused { refusal: Refusal { subject: spec.title.as_ref().map(ToString::to_string), cause: None, reason: reason.clone(), detail: reason.to_string() } };
    Some((body, StateText { title: Some(widget_core::missing::BLANK_VALUE.to_owned()), ..StateText::default() }))
}

fn emit(out: &mut Out<TableTarget>, key: Key, m: &Mark, within: Key, cx: &Ctx<'_>) {
    match m {
        Mark::Band { rect, role } => band(out, key, *rect, *role, cx),
        Mark::Fill { rect, colour, radius, is_bar } => {
            if *is_bar {
                out.eased(Eased::rect(key.child("eased"), within, *rect));
            }
            out.b.rect(key, *rect, &RectStyle::fill(*colour).radius(*radius));
            if *is_bar {
                out.b.select_slot(within);
            }
        }
        Mark::Ring { rect, colour, width, radius } => out.b.rect(key, *rect, &RectStyle::fill(Color::TRANSPARENT).radius(*radius).stroke(*width, *colour)),
        Mark::Focus { rect } => focus_ring(out, key, *rect, cx),
        Mark::Rule { rect, role } => out.b.rect(key, *rect, &RectStyle::fill(cx.ink(*role))),
        Mark::Hatch { rect } => out.b.hatch(key, *rect, &hatch(cx, cx.radius(RadiusRole::Mark))),
        Mark::Patch { rect } => out.b.hatch(key, *rect, &hatch(cx, 0.0)),
        Mark::TrimmedArt { rect, art } => trimmed_art(out, key, *rect, art, cx),
        Mark::Art { rect, art: a, radius, alone } => {
            if a.handle.is_empty() {
                widget_core::art::not_recorded(out, key, *rect, cx);
            } else if *alone {
                art_alone(out, key, *rect, a, *radius, cx);
            } else {
                art(out, key, *rect, a, *radius, cx);
            }
        }
        Mark::Line { from, to, width, colour } => out.b.line(key, (*from, *to), *width, *colour),
        Mark::Sector { centre, radius, angles, colour } => out.b.sector(key, *centre, (0.0, *radius), *angles, 0.0, *colour),
        Mark::Text { origin, text, ink } => out.b.text(key, *origin, text, *ink),
        Mark::Icon { rect, icon, ink } => widget_core::icons::draw(out, key, *rect, *icon, *ink),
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
        Mark::Patch { .. } => "patch",
        Mark::Art { .. } | Mark::TrimmedArt { .. } => "art",
        Mark::Line { .. } => "line",
        Mark::Sector { .. } => "sector",
        Mark::Text { .. } => "text",
        Mark::Icon { .. } => "icon",
        Mark::Shown { .. } => "shown",
    }
}

pub fn marks(model: &TableModel, l: &TableLayout, state: &TableState, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let spec = model.spec();
    if l.nav.is_empty() && l.notice.is_none() {
        let Some((body, text)) = withheld_state(model) else {
            let unavailable = spec.empty.as_ref().is_some_and(|e| e.unavailable);
            let said = match l.panes.iter().find_map(|p| p.nothing.as_ref()) {
                Some(topped) => Nothing::of(Some(topped), true),
                None => Nothing { said: spec.empty.as_ref().filter(|_| !unavailable).map(|e| &*e.message), pick: None, ranked: !unavailable && !model.is_empty() },
            };
            nothing("table", model.hour, &said, l.body, cx, out);
            return;
        };
        out.clock(model.hour);
        widget_core::states::marks(&body, &text, l.body, cx, out);
        return;
    }
    let rows_bottom = l.rows_top + l.whole;
    let table_rect = Rect::new(l.body.x0, l.head.map_or(l.rows_top, |h| h.y0), l.body.x1, rows_bottom);
    let title = spec.title.as_deref().unwrap_or("Table");
    out.clock(model.hour);
    crate::summary::draw(model, l.body, cx, out);
    let tree = (0..model.len()).any(|row| model.rows.info(row).branch);
    let (before, after) = spec.paged.map_or((0, 0), |p| (p.newer, p.older));
    let rows = u32::try_from(before.saturating_add(l.nav.len() as u64).saturating_add(after)).unwrap_or(u32::MAX);
    let columns = u32::try_from(l.fit.cols.len()).unwrap_or(u32::MAX);
    out.node(Node::new(table_key(), Role::Table, table_rect).name(title).grid(Grid::Table { rows, columns, tree }).clocked());
    let head_clips: Vec<(Rect, Rect)> = match l.head {
        Some(h) => l.panes.iter().map(|p| {
            let end = p.x + l.fit.room;
            let moving = p.x + l.fit.pinned_w;
            (Rect::new(p.x, h.y0, end.max(p.x), h.y1), Rect::new(moving, h.y0, end.max(moving), h.y1))
        }).collect(),
        None => Vec::new(),
    };
    for &(fixed, moving) in &head_clips {
        out.b.clip(fixed);
        out.b.clip(moving);
    }
    let body = Rect::new(l.body.x0, l.rows_top, l.body.x1, rows_bottom);
    let clip = out.b.clip(body);
    let offset = l.rows_top - l.scroll;
    let unheld: Vec<(f32, f32)> = l.panes.iter().map(|pane| widget_core::list::beside_held(l.placed.iter().find(|p| p.held && p.pane == pane.index).map(|p| (offset + p.top, p.height)), (l.rows_top, rows_bottom))).collect();
    let pinned: Vec<Rect> = l.panes.iter().map(|p| Rect::new(p.x, l.rows_top, p.x + p.width, rows_bottom)).collect();
    let scrolled: Vec<Rect> = l.panes.iter().map(|p| Rect::new(p.x + l.fit.pinned_w, l.rows_top, p.x + p.width, rows_bottom)).collect();
    let beside = |r: &Rect, pane: usize| unheld.get(pane).map_or(*r, |&(y0, y1)| Rect::new(r.x0, y0, r.x1, y1));
    let pinned_beside: Vec<Rect> = pinned.iter().enumerate().map(|(i, r)| beside(r, i)).collect();
    let scrolled_beside: Vec<Rect> = scrolled.iter().enumerate().map(|(i, r)| beside(r, i)).collect();
    for &r in pinned.iter().chain(&scrolled).chain(&pinned_beside).chain(&scrolled_beside) {
        out.b.clip(r);
    }
    out.group(Key::of(("table", "chrome")), l.chrome, |out| chrome(model, l, state.choices.opened, &head_clips, cx, out));
    let active = state.resize_column();
    if let Some(drag) = state.dragging.as_ref().filter(|drag| drag.moved) {
        let stamp = drawn_stamp((l.chrome, &drag.column, drag.start.x.to_bits(), drag.at.x.to_bits(), drag.at.y.to_bits()));
        out.group(Key::of(("table", "drag subject")), stamp, |out| drag_subject(model, l, state.choices.opened, drag, cx, out));
    } else if let Some(h) = l.head
        && (active.is_some() || matches!(state.list.hover, Some(TableTarget::Head(_) | TableTarget::HeadTool(..))))
    {
        let stamp = drawn_stamp((l.chrome, active, &state.list.hover));
        out.group(Key::of(("table", "header controls")), stamp, |out| {
            column_grips(model, l, active, &head_clips, cx, out);
            head_cue(model, l, state, h, &head_clips, cx, out);
            subject_tools(model, l, state, &head_clips, cx, out);
        });
    }
    if state.list.opening.is_some() {
        out.group(Key::of(("table", "header opening")), drawn_stamp((l.chrome, state.list.opening)), |out| head_opening(model, l, state, &head_clips, cx, out));
    }
    if let Some(more) = &l.more {
        more_columns(model, l, more, state.list.hover.as_ref() == Some(&TableTarget::Columns), cx, out);
    }

    let mut paint: Vec<usize> = (0..l.placed.len()).collect();
    paint.sort_by_key(|&i| {
        let p = &l.placed[i];
        (p.pane, p.row.map_or((1, p.line), |r| (0, r)))
    });
    let mut slots = vec![SlotId::NONE; l.placed.len()];
    for &i in &paint {
        let p = &l.placed[i];
        let opacity = if p.ghost { 0.0 } else { 1.0 };
        slots[i] = out.moving(Moving { key: Key::of(("table", "line", &p.id)), x: 0.0, y: p.top, offset, glide: !p.held, axis: None, opacity });
    }
    let ranked = |p: &Placed| l.fit.rank_w > 0.0 && !p.ghost && p.kind == PlacedKind::Row && p.level == 1 && p.rank > 0;
    let sorted = |p: &Placed| l.sort.is_some() && !p.ghost && p.kind == PlacedKind::Row && p.level == 1;
    let below = (l.extent <= l.viewport).then_some(l.extent);
    let bars = &cx.styles.bars;
    if l.fit.rank_w > 0.0 {
        let layered = out.layered(paint.iter().map(|&i| (Key::of(("table", "line", &l.placed[i].id)), l.placed[i].top)));
        paint = layered.into_iter().map(|k| paint[k]).collect();
    }
    for i in paint {
        let p = &l.placed[i];
        let base = Key::of(("table", "line", &p.id));
        let cue = sorted(p).then(|| {
            let (up, down) = (base.child("up"), base.child("down"));
            if ranked(p) {
                let tie = Some(u64::from(p.rank));
                let _ = out.ranked(Ranked { row: base, with: (None, None), place: p.rank, enter: below, leave: below, up, down, tie });
            } else {
                let shown = l.sort.and_then(|(c, _)| p.outs.iter().find(|o| o.column == usize::from(c))).and_then(|o| o.spoken.as_ref()).filter(|s| !s.printed.is_empty());
                let tie = shown.map(|s| widget_core::pose::tie_of(&s.printed));
                let place = u32::try_from(p.line).unwrap_or(u32::MAX).saturating_add(1);
                out.ordered(Ranked { row: base, with: (None, None), place, enter: None, leave: None, up, down, tie });
            }
            (up, down)
        }).filter(|_| ranked(p));
        let (pinned, scrolled) = if p.held { (&pinned, &scrolled) } else { (&pinned_beside, &scrolled_beside) };
        let (fixed, moving) = (pinned.get(p.pane).copied().unwrap_or(body), scrolled.get(p.pane).copied().unwrap_or(body));
        out.b.set_slot(slots[i]);
        if let Some(rect) = p.selected.filter(|_| !p.ghost) {
            let st = &cx.styles.table;
            let within = out.b.clip(fixed);
            out.b.set_clip(within);
            let (fill, edge) = (cx.ink(st.selected_band), cx.ink(st.accent_mark));
            let stamp = drawn_stamp((rect_bits(rect), st.selected_edge.to_bits(), fill, edge, cx.radius(RadiusRole::Control).to_bits()));
            out.group(base.child("selected group"), stamp, |out| {
                band(out, base.child("selected band"), rect, st.selected_band, cx);
                out.b.rect(base.child("selected edge"), Rect::new(rect.x0, rect.y0, rect.x0 + st.selected_edge, rect.y1), &RectStyle::fill(edge));
            });
        }
        let gap: Vec<_> = p.marks.iter().filter_map(|(tag, m)| match m {
            Mark::Rule { rect, role } if *tag == GAP => Some((rect_bits(*rect), *role)),
            _ => None,
        }).collect();
        out.group(base.child("group"), drawn_stamp((p.stamp, rect_bits(fixed), rect_bits(moving), gap)), |out| row(p, base, fixed, moving, cx, out));
        if !p.ghost && l.fit.rank_w > 0.0 {
            out.still();
            let clip = out.b.clip(fixed);
            out.b.set_clip(clip);
            for (tag, mark) in &p.marks {
                if *tag == RANK && let Mark::Text { origin, text, ink } = mark {
                    let at = Point::new(origin.x, (offset + p.top).round() + origin.y);
                    out.b.text(Key::of(("table", "place", p.pane, p.line)), at, text, *ink);
                }
            }
        }
        if let Some(keys) = cue.filter(|_| cx.styles.table.show_rank_cues && l.fit.markers) {
            let size = bars.rank_cue_size;
            let x = l.panes[p.pane].x + crate::fit::rank_right(cx) + f32::midpoint(cx.styles.ranked_row.rank_cue_width - size, 0.0);
            let mark = Rect::from_size(x.round(), (f32::midpoint(p.height, 0.0) - f32::midpoint(size, 0.0)).round(), size, size);
            rank_cues(out, base.child("cues"), keys, mark, cx);
        }
    }
    if l.stacked {
        let titled = l.titled();
        for p in l.panes.iter().filter(|p| p.title.is_some()) {
            let top = p.geo.lead - titled;
            if top + titled < l.scroll || top > l.scroll + l.whole {
                continue;
            }
            let key = Key::of(("table", "pane-title-line", p.index));
            let slot = out.moving(Moving { key, x: 0.0, y: top, offset, glide: true, axis: None, opacity: 1.0 });
            out.b.set_slot(slot);
            out.b.set_clip(clip);
            out.group(key.child("group"), l.chrome, |out| pane_title(model, p, (0.0, titled), None, cx, out));
        }
    }
    out.b.set_clip(clip);
    for (p, &slot) in l.placed.iter().zip(&slots).filter(|(p, _)| !p.ghost) {
        let base = Key::of(("table", "line", &p.id));
        out.b.set_slot(slot);
        let before = model.spec().paged.map_or(0, |paged| paged.newer);
        let index = l.nav_of(p.line).map(|at| u32::try_from(before.saturating_add(at as u64)).unwrap_or(u32::MAX));
        out.group(base.child(("nodes", index)), p.stamp, |out| nodes(l, p, index, base, out));
    }
    out.b.set_clip(ClipId::WIDGET);
    out.still();
    widget_core::frame::row_rail(Key::of(("table", "rail")), l.body.with_y(l.rows_top, l.rows_top + l.viewport), l.scroll, &l.rows(model), cx, out);
    let columns = Rect::new(l.body.x0 + l.fit.pinned_w, l.rows_top, l.body.x0 + l.fit.room, l.rows_top + l.viewport);
    widget_core::frame::column_rail(Key::of(("table", "rail", "across")), columns, l.scroll_x, l.max_scroll_x, cx, out);
    if let Some((rect, text, stamp)) = &l.fresh {
        let key = Key::of(("table", "fresh"));
        out.group(key.child("group"), *stamp, |out| {
            let st = &cx.styles.table;
            out.b.rect(key, *rect, &RectStyle::fill(cx.ink(st.accent_mark)).radius(f32::midpoint(rect.height(), 0.0)));
            out.b.text(key.child("text"), Point::new((rect.x0 + st.action_pad_x).round(), baseline(rect.y0, rect.height(), text)), text, cx.ink(scene_style::ColourRole::TextOnAccent));
            out.area(TableTarget::Fresh, *rect);
            out.b.node_in(Node::new(key, Role::Button, *rect).name(crate::layout::FRESH), table_key());
        });
    }
}

fn chrome(model: &TableModel, l: &TableLayout, expanded: bool, head_clips: &[(Rect, Rect)], cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let st = &cx.styles.table;
    if let Some((r, text, name)) = &l.notice {
        let key = Key::of(("table", "notice"));
        let band = Rect::new(r.x0 + st.row_margin_x, r.y0 + cx.hairline(), r.x1 - st.row_margin_x, r.y1 - cx.hairline());
        out.b.hatch(key.child("hatch"), band, &hatch(cx, cx.radius(RadiusRole::Mark)));
        out.b.text(key, Point::new((band.x0 + st.cell_pad_x).round(), baseline(r.y0, r.height(), text)), text, cx.ink(st.missing_ink));
        out.b.node_in(Node::new(key, Role::Status, *r).name(name.clone()), table_key());
    }

    if !l.stacked {
        let title_top = crate::layout::titles_top(l) - if l.panes.iter().any(|p| p.title.is_some()) { st.pane_title_height } else { 0.0 };
        for p in &l.panes {
            let beside = l.more.as_ref().filter(|m| p.index + 1 == l.panes.len() && m.rect.y1 <= title_top + st.pane_title_height);
            pane_title(model, p, (title_top, st.pane_title_height), beside.map(|m| m.rect.x0), cx, out);
        }
    }

    if let Some(h) = l.head {
        for (i, head) in l.heads.iter().enumerate() {
            let pane = i / l.fit.cols.len().max(1);
            let clip = head_clips.get(pane).map_or(ClipId::WIDGET, |&(fixed, moving)| out.b.clip(if head.scrolled { moving } else { fixed }));
            out.b.set_clip(clip);
            let key = Key::of(("table", "head", pane, head.column));
            let top_h = cx.ty(st.head_font).line_height;
            let block = |sub_h: f32| (h.y0 + f32::midpoint(h.height(), -(top_h + sub_h))).round().max(h.y0);
            let parts_h = cx.ty(TypeRole::Micro).line_height;
            let mut parts_y = None;
            if let Some(subject) = &model.look(head.column).subject {
                subject_head(head, expanded && crate::layout::stacked_subjects(model, cx), subject, key, cx, out);
            } else if !head.parts.is_empty() {
                let block_y = block(parts_h);
                out.b.text(key, Point::new(head.x, baseline(block_y, top_h, &head.text)), &head.text, head.ink);
                parts_y = Some(block_y + top_h);
            } else {
                if let Some((rect, art)) = &head.icon {
                    widget_core::art::trimmed_icon(out, key.child("icon"), *rect, art, 1.0, cx);
                }
                out.b.text(key, Point::new(head.x, baseline(h.y0, h.height(), &head.text)), &head.text, head.ink);
            }
            if let Some(d) = head.sorted {
                widget_core::paint::sort_arrow(out, key, Point::new(head.arrow_x, f32::midpoint(h.y0, h.y1)), d == widget_core::value::Direction::Descending, cx);
            }
            for (k, (x, t)) in head.parts.iter().enumerate() {
                let y = parts_y.map_or(h.y1 - t.descent - cx.hairline(), |top| baseline(top, parts_h, t));
                out.b.text(key.child(("part", k)), Point::new(*x, y), t, cx.ink(st.tertiary_ink));
            }
            let seen = head_clips.get(pane).map_or(head.rect, |&(fixed, moving)| shown_part(head.rect, if head.scrolled { moving } else { fixed }));
            out.area(TableTarget::Head(model.columns()[head.column].key.clone()), seen);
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
            if let Some(crate::model::HeadGroup::Parts(parts)) = &look.head {
                said.extend(parts.iter().map(|part| part.label.to_string()));
            }
            if !sort.is_empty() {
                said.push(sort.to_owned());
            }
            let mut node = Node::new(key, Role::ColumnHeader, seen).name(label);
            if !said.is_empty() {
                node = node.value(String::new(), said.join("; "));
            }
            out.b.node_in(node, table_key());
        }
        let grip = f32::midpoint(st.cell_pad_x, 0.0);
        for (i, head) in l.heads.iter().enumerate() {
            let pane = i / l.fit.cols.len().max(1);
            let clip = head_clips.get(pane).map_or(ClipId::WIDGET, |&(fixed, moving)| out.b.clip(if head.scrolled { moving } else { fixed }));
            out.b.set_clip(clip);
            out.area(TableTarget::Edge(model.columns()[head.column].key.clone()), Rect::new(head.rect.x1 - grip, head.rect.y0, head.rect.x1 + grip, head.rect.y1));
        }
        out.b.set_clip(ClipId::WIDGET);
        if st.show_head_rule {
            out.b.rect(Key::of(("table", "head-rule")), Rect::new(h.x0, h.y1 - cx.hairline(), h.x1, h.y1), &RectStyle::fill(cx.ink(st.head_rule)));
        }
    }

}

fn column_grips(model: &TableModel, l: &TableLayout, active: Option<&str>, clips: &[(Rect, Rect)], cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    out.b.set_clip(ClipId::WIDGET);
    let st = &cx.styles.table;
    for (i, head) in l.heads.iter().enumerate() {
        let pane = i / l.fit.cols.len().max(1);
        let (fixed, moving) = clips[pane];
        let clip = if head.scrolled { moving } else { fixed };
        let x = head.rect.x1;
        if x <= clip.x0 || x > clip.x1 {
            continue;
        }
        let hot = active == Some(&*model.columns()[head.column].key);
        let (width, role) = if hot { (st.selected_edge, st.accent_mark) } else { (cx.hairline(), st.head_rule) };
        let height = cx.ty(st.head_font).line_height;
        let y = (head.rect.centre().y - f32::midpoint(height, 0.0)).round();
        let rect = Rect::from_size((x - width).round(), y, width, height);
        out.b.rect(Key::of(("table", "divider", pane, head.column)), rect, &RectStyle::fill(cx.ink(role)));
    }
}

fn head_opening(model: &TableModel, l: &TableLayout, state: &TableState, clips: &[(Rect, Rect)], cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let st = &cx.styles.table;
    for (i, head) in l.heads.iter().enumerate().filter(|(_, head)| state.opens(model.look(head.column).subject.as_ref().and_then(|subject| subject.detail.as_ref()))) {
        let pane = i / l.fit.cols.len().max(1);
        let clip = clips.get(pane).map_or(ClipId::WIDGET, |&(fixed, moving)| out.b.clip(if head.scrolled { moving } else { fixed }));
        out.b.set_clip(clip);
        let edge = Rect::new(head.rect.x0, head.rect.y1 - st.selected_edge, head.rect.x1, head.rect.y1);
        out.b.rect(Key::of(("table", "head opening", pane, head.column)), edge, &RectStyle::fill(cx.ink(st.accent_mark)));
    }
    out.b.set_clip(ClipId::WIDGET);
}

fn head_cue(model: &TableModel, l: &TableLayout, state: &TableState, h: Rect, clips: &[(Rect, Rect)], cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let Some(TableTarget::Head(hovered)) = &state.list.hover else { return };
    for (i, head) in l.heads.iter().enumerate().filter(|(_, head)| model.columns()[head.column].key == *hovered) {
        let Some(d) = head.cue else { continue };
        let pane = i / l.fit.cols.len().max(1);
        let clip = clips.get(pane).map_or(ClipId::WIDGET, |&(fixed, moving)| out.b.clip(if head.scrolled { moving } else { fixed }));
        out.b.set_clip(clip);
        let key = Key::of(("table", "head cue", pane, head.column));
        widget_core::paint::sort_cue(out, key, Point::new(head.arrow_x, f32::midpoint(h.y0, h.y1)), d == widget_core::value::Direction::Descending, cx);
    }
    out.b.set_clip(ClipId::WIDGET);
}

fn pane_title(model: &TableModel, p: &crate::layout::PaneGeo, row: (f32, f32), end: Option<f32>, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let st = &cx.styles.table;
    let Some((text, flag, ink)) = &p.title else { return };
    let mut x = p.x;
    if let Some(f) = flag {
        let r = Rect::from_size(x, (row.0 + f32::midpoint(row.1, -st.flag_h)).round(), st.flag_w, st.flag_h);
        art(out, Key::of(("table", "pane-flag", p.index)), r, f, cx.radius(RadiusRole::Mark), cx);
        x += st.flag_w + st.flag_gap;
    }
    let key = Key::of(("table", "pane-title", p.index));
    out.b.text(key, Point::new(x.round(), baseline(row.0, row.1, text)), text, *ink);
    let name: String = model.spec().panes.get(p.index).map_or_else(String::new, |pane| crate::cells::name_of(&pane.title).spoken);
    let x1 = end.unwrap_or(p.x + p.width);
    out.b.node_in(Node::new(key, Role::Label, Rect::new(p.x, row.0, x1, row.0 + row.1)).name(name), table_key());
}

fn shown_part(rect: Rect, clip: Rect) -> Rect {
    let x0 = rect.x0.clamp(clip.x0, clip.x1);
    Rect::new(x0, rect.y0, rect.x1.clamp(x0, clip.x1), rect.y1)
}


fn more_columns(model: &TableModel, l: &TableLayout, more: &crate::layout::More, hovered: bool, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let st = &cx.styles.table;
    let key = Key::of(("table", "more columns"));
    let names: Vec<&str> = l.fit.hidden.iter().map(|&c| &*model.columns()[c].label).collect();
    let said = format!("{}: {}", more.text_label(), names.join(", "));
    out.b.set_clip(ClipId::WIDGET);
    out.group(key.child("group"), drawn_stamp((rect_bits(more.rect), hovered, &said)), |out| {
        band(out, key.child("band"), more.rect, if hovered { st.control_hover_band } else { st.control_band }, cx);
        let at = Point::new((more.rect.x0 + cx.space(scene_style::SpaceRole::Xs)).round(), baseline(more.rect.y0, more.rect.height(), &more.text));
        let ink = cx.ink(if hovered { st.primary_ink } else { st.secondary_ink });
        out.b.text(key, at, &more.text, ink);
        widget_core::icons::draw(out, key.child("chevron"), more.chevron, widget_core::icons::Icon::ChevronDown, ink);
        out.area(TableTarget::Columns, more.rect);
        out.b.node_in(Node::new(key, Role::Button, more.rect).name(said.clone()), table_key());
    });
}

fn drag_subject(model: &TableModel, l: &TableLayout, expanded: bool, drag: &crate::SubjectDrag, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let Some(source) = l.heads.iter().find(|head| model.columns()[head.column].key == drag.column) else { return };
    let Some(subject) = &model.look(source.column).subject else { return };
    let Some(bounds) = l.head else { return };
    let key = Key::of(("table", "lifted subject"));
    let st = &cx.styles.table;
    let accent = cx.ink(st.accent_mark);
    let dx = (drag.at.x - drag.start.x).round();
    let mut lifted = source.clone();
    lifted.rect = lifted.rect.translate(dx, 0.0);
    lifted.x += dx;
    if let Some((icon, _)) = &mut lifted.icon {
        *icon = icon.translate(dx, 0.0);
    }
    lifted.tools.clear();
    let clip = out.b.clip(bounds);
    out.b.set_clip(clip);
    let card = RectStyle::fill(cx.ink(scene_style::ColourRole::MenuPlate)).radius(cx.radius(RadiusRole::Control)).stroke(cx.hairline(), accent);
    out.b.rect(key.child("plate"), lifted.rect, &card);
    subject_head(&lifted, expanded && crate::layout::stacked_subjects(model, cx), subject, key, cx, out);
    if let Some(target) = drag.destination(l, model).filter(|head| head.column != source.column) {
        let x = if target.column < source.column { target.rect.x0 } else { target.rect.x1 - st.selected_edge };
        let x = x.clamp(bounds.x0, (bounds.x1 - st.selected_edge).max(bounds.x0));
        out.b.rect(key.child("insert"), Rect::from_size(x, bounds.y0, st.selected_edge, bounds.height()), &RectStyle::fill(accent));
    }
    out.b.set_clip(ClipId::WIDGET);
}

fn subject_head(head: &crate::layout::Head, art_above: bool, subject: &crate::model::Subject, key: Key, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let st = &cx.styles.table;
    let h = head.rect;
    let (x0, x1) = (head.x, head.rect.x1 - st.cell_pad_x);
    let room = (x1 - x0).max(0.0);
    let top_room = head.tools.first().map_or(room, |(_, rect)| (rect.x0 - st.action_gap - x0).clamp(0.0, room));
    let top = h.y0 + st.cell_pad_x;
    if let Some((rect, art)) = &head.icon {
        trimmed_art(out, key.child("art"), *rect, art, cx);
    } else if art_above && top_room > 0.0 && let Some(a) = &subject.art {
        let w = st.subject_art_w.min(top_room);
        trimmed_art(out, key.child("art"), Rect::from_size(x0.round(), top.round(), w, st.subject_art_h), a, cx);
    }
    let sub_style = cx.ty(st.subject_sub_font);
    let name_style = cx.ty(st.subject_name_font);
    let bottom = h.y1 - st.cell_pad_x;
    let sub_top = bottom - sub_style.line_height;
    let mark = subject.mark.as_ref().map(|m| cx.shape(m, st.subject_mark_font, None));
    let mark_w = mark.as_ref().map_or(0.0, |m| m.width + st.flag_gap);
    let flag_w = subject.flag.as_ref().map_or(0.0, |_| st.flag_w);
    let gap = f32::midpoint(st.flag_gap, 0.0);
    let fits = |t: &scene_marks::ShapedText| mark_w + flag_w + gap + t.width <= room;
    let sub = [subject.sub.as_ref(), subject.short.as_ref()].into_iter().flatten().map(|sub| cx.shape(sub, st.subject_sub_font, None)).find(fits);
    let mut sub_x = x0 + mark_w;
    if let Some(f) = subject.flag.as_ref().filter(|_| mark_w + flag_w <= room) {
        let r = Rect::from_size(sub_x.round(), (sub_top + f32::midpoint(sub_style.line_height, -st.flag_h)).round(), st.flag_w, st.flag_h);
        widget_core::art::flag(out, key.child("flag"), r, f, cx);
        sub_x += st.flag_w + gap;
    }
    if let Some(text) = &sub {
        out.b.text(key.child("sub"), Point::new(sub_x.round(), baseline(sub_top, sub_style.line_height, text)), text, cx.ink(st.tertiary_ink));
    }
    let mut y = sub_top - st.subject_gap - name_style.line_height * (head.subject_prefix.len() + 1) as f32;
    for (k, line) in head.subject_prefix.iter().chain([&head.text]).enumerate() {
        out.b.text(key.child(("name", k)), Point::new(head.x, baseline(y, name_style.line_height, line)), line, cx.ink(st.primary_ink));
        y += name_style.line_height;
    }
    if let Some(text) = mark {
        if text.width <= room {
            out.b.text(key.child("mark"), Point::new(x0.round(), baseline(sub_top, sub_style.line_height, &text)), &text, cx.ink(st.accent_ink));
        }
        out.b.rect(key.child("rule"), Rect::new(h.x0 + st.cell_pad_x, h.y1 - st.selected_edge, x1, h.y1), &RectStyle::fill(cx.ink(st.accent_mark)).radius(f32::midpoint(st.selected_edge, 0.0)));
    }
}

fn trimmed_art(out: &mut Out<TableTarget>, key: Key, rect: Rect, art: &widget_core::Art, cx: &Ctx<'_>) {
    if !widget_core::art::trimmed_icon(out, key, rect, art, 1.0, cx) {
        if art.why_missing().is_some() {
            widget_core::art::not_recorded(out, key, rect, cx);
        } else {
            widget_core::art::stand_in(out, key, rect, cx);
        }
    }
}

fn subject_tools(model: &TableModel, l: &TableLayout, state: &TableState, head_clips: &[(Rect, Rect)], cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let hovered = match &state.list.hover {
        Some(TableTarget::Head(c) | TableTarget::HeadTool(c, _)) => Some(c.clone()),
        _ => None,
    };
    let st = &cx.styles.table;
    for (i, head) in l.heads.iter().enumerate().filter(|(_, head)| !head.tools.is_empty()) {
        let column = model.columns()[head.column].key.clone();
        let hot = hovered.as_ref() == Some(&column);
        let pane = i / l.fit.cols.len().max(1);
        let clip = head_clips.get(pane).map_or(ClipId::WIDGET, |&(fixed, moving)| out.b.clip(if head.scrolled { moving } else { fixed }));
        out.b.set_clip(clip);
        for &(tool, rect) in &head.tools {
            let key = Key::of(("table", "head-tool", head.column, tool.label()));
            let pressed = state.list.hover.as_ref() == Some(&TableTarget::HeadTool(column.clone(), tool));
            if hot {
                band(out, key.child("band"), rect, if pressed { st.head_tool_band } else { st.control_band }, cx);
            }
            let size = rect.width();
            let s = st.glyph_size.min(size);
            let icon = match tool {
                crate::layout::HeadTool::Baseline => widget_core::icons::Icon::Pin,
                crate::layout::HeadTool::Remove => widget_core::icons::Icon::Close,
            };
            let ink = cx.ink(if hot { st.secondary_ink } else { st.tertiary_ink });
            widget_core::icons::draw(out, key.child("icon"), Rect::from_size((rect.x0 + f32::midpoint(size, -s)).round(), (rect.y0 + f32::midpoint(size, -s)).round(), s, s), icon, ink);
            out.area(TableTarget::HeadTool(column.clone(), tool), rect);
            out.b.node_in(Node::new(key, Role::Button, rect).name(tool.label()), table_key());
        }
    }
    out.b.set_clip(ClipId::WIDGET);
}

fn row(p: &Placed, base: Key, fixed: Rect, moving: Rect, cx: &Ctx<'_>, out: &mut Out<TableTarget>) {
    let (clip, scrolled) = (out.b.clip(fixed), out.b.clip(moving));
    let mut keys = Keys { base, last: ROW, n: 0 };
    for text in [false, true] {
        for pinned in [true, false] {
            out.b.set_clip(if pinned { clip } else { scrolled });
            let own = if pinned { &p.marks } else { &p.scrolled };
            for (tag, m) in own.iter().filter(|(tag, m)| *tag != RANK && !m.is_shown() && m.is_text() == text) {
                let k = keys.next(*tag, kind_of(m));
                emit(out, k, m, base, cx);
            }
            for c in p.outs.iter().filter(|c| c.pinned == pinned) {
                let tag = u16::try_from(c.column).unwrap_or(CELL);
                for m in c.marks.iter().filter(|m| !m.is_shown() && m.is_text() == text) {
                    let k = keys.next(tag, kind_of(m));
                    emit(out, k, m, base, cx);
                }
            }
        }
    }
    out.b.set_clip(clip);
    if p.ghost {
        return;
    }
    for (target, rect) in p.areas.iter().filter(|(t, _)| !t.is_action()) {
        out.area(target.clone(), *rect);
    }
    for c in &p.outs {
        out.b.set_clip(if c.pinned { clip } else { scrolled });
        for (target, rect) in &c.areas {
            out.area(target.clone(), *rect);
        }
    }
    out.b.set_clip(clip);
    for (target, rect) in p.areas.iter().filter(|(t, _)| t.is_action()) {
        out.area(target.clone(), *rect);
    }
}

fn nodes(l: &TableLayout, p: &Placed, index: Option<u32>, base: Key, out: &mut Out<TableTarget>) {
    let rect = p.row_band(&l.panes[p.pane]);
    let node_key = base.child("node");
    let mut node = Node::new(node_key, Role::Row, rect).name(p.name.clone());
    if let Some(h) = p.hour {
        node = node.hour(h);
    }
    match p.kind {
        PlacedKind::Row => {
            let mut parts = Vec::new();
            if p.rank > 0 && (l.fit.rank_w > 0.0 || l.fit.rank_folded) {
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
    if let Some(index) = index {
        let tree = matches!(p.kind, PlacedKind::Row) && (p.level > 1 || p.open.is_some());
        node = node.grid(Grid::Row { index, level: tree.then_some(p.level.max(1)), expanded: p.open });
    }
    let id = out.b.node_in(node, table_key());
    if let Some((rect, on)) = p.collect {
        out.node(Node::new(base.child("collect"), Role::Button, rect).parent(id).name(if on { crate::layout::COMPARING } else { crate::layout::COMPARE }));
    }
    for c in p.cells() {
        let key = base.child(("cell-node", c.column));
        out.node(Node::new(key, Role::Cell, c.rect).parent(id).name(c.label.clone()).value(c.printed.clone(), c.spoken.clone()));
    }
}
