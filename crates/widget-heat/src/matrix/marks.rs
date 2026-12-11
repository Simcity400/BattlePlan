use scene_marks::{Color, Corners, Key, Node, Paint, Point, Rect, RectStyle, Role};
use widget_core::art::{flag, flag_alone};
use widget_core::ctx::{Ctx, baseline};
use widget_core::icons::{self, Icon};
use widget_core::out::{Eased, Exit, Leave, Moving, Out, Slide};
use widget_core::paint::{focus_ring, lift_plate, ramp_id};
use widget_core::states::{Nothing, nothing};

use crate::legend;
use crate::matrix::layout::{ADD, CellLook, MatrixLayout, MatrixState, MatrixTarget, PlacedRow, parts_state, ramp_kind};
use crate::matrix::model::MatrixModel;

pub const REMOVE: &str = "Remove";

pub fn table_key() -> Key {
    Key::of(("heat-matrix", "table"))
}

fn slot(name: &'static str) -> Key {
    Key::of(("heat-matrix", "slot", name))
}

fn body_slot() -> Key {
    Key::of("body")
}

struct Clips {
    cells: Rect,
    heads: Rect,
    cols: Rect,
    margin: Option<Rect>,
    rows: Rect,
}

fn clips(l: &MatrixLayout) -> Clips {
    let g = &l.geo;
    let bottom = (g.grid.y0 + l.whole).min(g.grid.y1);
    Clips {
        cells: Rect::new(g.grid.x0, g.grid.y0, g.grid.x1, bottom),
        heads: Rect::new(g.body.x0, g.grid.y0, g.grid.x0, bottom),
        cols: Rect::new(g.grid.x0, g.top, g.grid.x1, g.grid.y0),
        margin: g.margin.map(|m| Rect::new(m.x0, m.y0, m.x1, m.y1.min(bottom))),
        rows: Rect::new(g.body.x0, g.grid.y0, g.margin.map_or(g.grid.x1, |m| m.x1), bottom),
    }
}

fn enter(out: &mut Out<MatrixTarget>, name: &'static str, clip: Rect) {
    let s = out.b.select_slot(slot(name));
    out.b.set_slot(s);
    let c = out.b.clip(clip);
    out.b.set_clip(c);
}

fn row_slot(row: &str) -> Key {
    Key::of(("heat-matrix", "row-slot", row))
}

fn cell_slot(row: &str, column: &str) -> Key {
    Key::of(("heat-matrix", "cell-slot", row, column))
}

fn column_slot(column: &str) -> Key {
    Key::of(("heat-matrix", "column-slot", column))
}

fn row_member(row: &str) -> Key {
    Key::of(("heat-matrix", "row-member", row))
}

fn column_member(column: &str) -> Key {
    Key::of(("heat-matrix", "column-member", column))
}

fn enter_slot(out: &mut Out<MatrixTarget>, key: Key, clip: Rect) {
    let s = out.b.select_slot(key);
    out.b.set_slot(s);
    let c = out.b.clip(clip);
    out.b.set_clip(c);
}

fn slides(m: &MatrixModel, l: &MatrixLayout, out: &mut Out<MatrixTarget>) {
    let g = &l.geo;
    let (left, top) = (g.grid.x0 - l.scroll_x, g.grid.y0 - l.scroll_y);
    let beyond_rows = g.rows_extent;
    let beyond_cols = g.extent_x;
    let right = l.scroll_x + g.grid.width() + g.cw;
    let below = l.scroll_y + g.grid.height() + g.ch;
    out.members(m.rows.rows().iter().map(|r| row_member(r.key.as_str())).chain(m.columns.rows().iter().map(|c| column_member(&c.key.0))));
    let leaves_right = |column: &str, along| Exit { member: column_member(column), to: right, along };
    let leaves_down = |row: &str, along| Exit { member: row_member(row), to: below, along };
    for p in &l.columns {
        let enter = l.entered_columns.contains(&p.key).then(|| (Point::new(beyond_cols, 0.0), widget_core::out::UNSCALED));
        let leave = Some(Leave { x: Some(leaves_right(&p.key, None)), y: None, fit: None });
        out.slide(Slide { key: column_slot(&p.key), at: Point::new(p.x, 0.0), offset: Point::new(left - p.x, 0.0), enter, leave, opacity: 1.0 });
    }
    for p in &l.visible {
        let new_row = l.entered_rows.contains(&p.key);
        let enter = new_row.then(|| (Point::new(0.0, beyond_rows), widget_core::out::UNSCALED));
        let leave = Some(Leave { x: None, y: Some(leaves_down(p.key.as_str(), None)), fit: None });
        out.slide(Slide { key: row_slot(p.key.as_str()), at: Point::new(0.0, p.y), offset: Point::new(0.0, top - p.y), enter, leave, opacity: 1.0 });
        for (c, cell) in l.columns.iter().zip(&p.cells) {
            let shrink = l.shrink.as_ref().filter(|(r, col, _)| *r == p.key && *col == cell.column).map(|(.., bar)| {
                let grown = Slide::growing(cell_slot(p.key.as_str(), &cell.column), *bar, cell.rect);
                grown.enter.map(|(t, s)| (Point::new(t.x - left + c.x, t.y - top + p.y), s))
            });
            let enter = match shrink.flatten() {
                Some(e) => Some(e),
                None if new_row => Some((Point::new(c.x, beyond_rows), widget_core::out::UNSCALED)),
                None => l.entered_columns.contains(&cell.column).then(|| (Point::new(beyond_cols, p.y), widget_core::out::UNSCALED)),
            };
            let leave = Some(Leave { x: Some(leaves_right(&cell.column, Some(column_slot(&cell.column)))), y: Some(leaves_down(p.key.as_str(), Some(row_slot(p.key.as_str())))), fit: None });
            out.slide(Slide { key: cell_slot(p.key.as_str(), &cell.column), at: Point::new(c.x, p.y), offset: Point::new(left - c.x, top - p.y), enter, leave, opacity: 1.0 });
        }
    }
    out.still();
}

fn leave(out: &mut Out<MatrixTarget>) {
    let s = out.b.select_slot(body_slot());
    out.b.set_slot(s);
    out.b.set_clip(scene_marks::ClipId::WIDGET);
}

fn cell_radius(cx: &Ctx<'_>) -> f32 {
    cx.radius(cx.styles.heat_matrix.cell_radius)
}

pub fn says_nothing(model: &MatrixModel, l: &MatrixLayout) -> bool {
    match &l.drilled {
        Some(d) => crate::breakdown::says_nothing_in(&d.model, &d.layout),
        None => l.model(model).rows.is_empty() || l.model(model).columns.is_empty(),
    }
}

pub fn marks(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    if let Some(d) = &l.drilled {
        crate::breakdown::marks_into(&d.model, &d.layout, &parts_state(state), cx, out, &MatrixTarget::Part, Some(l.grow.unwrap_or_else(|| crate::breakdown::bar_rect(&d.layout).unwrap_or(d.layout.body))));
        return;
    }
    let m = l.model(model);
    let g = &l.geo;
    if says_nothing(model, l) {
        let said = Nothing::of(m.spec.0.empty.as_ref(), false);
        nothing("heat-matrix", m.hour, &said, g.body, cx, out);
        return;
    }
    let place = |out: &mut Out<MatrixTarget>, name: &'static str, x: f32, y: f32| {
        out.moving(Moving { key: slot(name), x, y, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
    };
    place(out, "cells", g.grid.x0 - l.scroll_x, g.grid.y0 - l.scroll_y);
    place(out, "heads", 0.0, g.grid.y0 - l.scroll_y);
    place(out, "cols", g.grid.x0 - l.scroll_x, 0.0);
    out.still();
    let c = clips(l);
    out.clock(m.hour);
    out.node(Node::new(table_key(), Role::Table, g.grid).clocked());
    out.group(Key::of(("heat-matrix", "chrome")), l.chrome, |out| chrome(l, cx, out));
    rails(l, &c, cx, out);
    lift(model, l, state, &c, cx, out);
    out.group(Key::of(("heat-matrix", "under")), l.overlay, |out| under(model, l, state, &c, cx, out));
    slides(m, l, out);
    out.group(Key::of(("heat-matrix", "columns")), l.heads, |out| columns(l, &c, cx, out));
    for p in &l.visible {
        out.group(Key::of(("heat-matrix", "row", p.key.as_str())), p.stamp, |out| row(l, p, &c, cx, out));
    }
    if let Some((top, text)) = &l.add {
        let hovered = state.list.hover == Some(MatrixTarget::Add);
        let ink = if hovered { cx.ink(cx.styles.heat_matrix.name_ink) } else { cx.ink(cx.styles.heat_matrix.muted_ink) };
        let r = Rect::new(g.body.x0, *top, g.body.x0 + text.width, top + g.ch);
        let stamp = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            ([r.x0, r.y0, r.x1, r.y1, c.rows.x0, c.rows.y0, c.rows.x1, c.rows.y1].map(f32::to_bits), ink.0).hash(&mut h);
            scene_marks::Stamp::of(h.finish())
        };
        out.group(Key::of(("heat-matrix", "add-group")), stamp, |out| {
            enter(out, "heads", c.rows);
            out.b.text(Key::of(("heat-matrix", "add")), Point::new(g.body.x0, baseline(*top, g.ch, text)), text, ink);
            out.area(MatrixTarget::Add, r);
            out.b.node_in(Node::new(Key::of(("heat-matrix", "add-node")), Role::Button, r).name(ADD.to_owned()), table_key());
            leave(out);
        });
    }
    out.group(Key::of(("heat-matrix", "over")), l.overlay, |out| over(model, l, state, &c, cx, out));
}

fn rails(l: &MatrixLayout, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let (g, f) = (&l.geo, &cx.styles.frame);
    leave(out);
    if let Some(rail) = widget_core::list::rail(c.rows, (l.scroll_y, l.whole, g.extent_y), f) {
        widget_core::frame::rail(Key::of(("heat-matrix", "rail", "down")), (rail, l.chrome), cx, out);
    }
    if let Some(rail) = widget_core::list::rail_across(c.cells, (l.scroll_x, g.grid.width(), g.extent_x), f) {
        widget_core::frame::rail(Key::of(("heat-matrix", "rail", "across")), (rail, l.chrome), cx, out);
    }
}

fn chrome(l: &MatrixLayout, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    leave(out);
    if let Some((x, t)) = &l.margin_head {
        out.b.text(Key::of(("heat-matrix", "margin-head")), Point::new(x.round(), baseline(g.top, st.column_head_height, t)), t, cx.ink(st.muted_ink));
    }
    legend::draw(out, Key::of(("heat-matrix", "legend")), &l.legend_marks.marks, cx);
    for (rect, id, hidden) in &l.legend_marks.hits {
        let key = Key::of(("heat-matrix", "legend-entry", &**id));
        out.area(MatrixTarget::Legend(id.clone()), *rect);
        let label = l.legend.entries.iter().find(|e| e.id.as_ref() == Some(id)).map_or(if *hidden { widget_core::paint::MORE } else { widget_core::paint::FEWER }, |e| e.label.as_str());
        out.node(widget_core::legend_toggle::node(key, *rect, &l.legend_marks.spoken(label, id), *hidden));
    }
}

fn columns(l: &MatrixLayout, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    for p in &l.columns {
        enter_slot(out, column_slot(&p.key), c.cols);
        let k = Key::of(("heat-matrix", "col", &*p.key));
        if let Some((r, a)) = &p.art {
            flag_alone(out, k.child("art"), *r, a, cx);
        }
        if let Some((x, t, ink)) = &p.code {
            out.b.text(k.child("code"), Point::new(*x, baseline(g.top, st.column_head_height, t)), t, *ink);
        }
        let rect = Rect::new(p.x, g.top, p.x + g.cw, g.grid.y0);
        out.area(MatrixTarget::Column(p.key.clone()), rect);
        out.b.node_in(Node::new(k.child("node"), Role::ColumnHeader, rect).name(p.name.clone()), table_key());
    }
    leave(out);
}

fn cell_style(look: &CellLook, l: &MatrixLayout, radius: f32, cx: &Ctx<'_>) -> Option<RectStyle> {
    let st = &cx.styles.heat_matrix;
    match look {
        CellLook::Ramp { t, .. } => Some(RectStyle::paint(Paint::Ramp { ramp: ramp_id(ramp_kind(l)), t: *t, alpha: 1.0 }).radius(radius)),
        CellLook::Fill(colour) => Some(RectStyle::fill(*colour).radius(radius)),
        CellLook::Track => Some(RectStyle::fill(cx.ink(st.track_ground)).radius(radius)),
        CellLook::Missing => Some(RectStyle::fill(cx.ink(cx.styles.missing.hatch_ground)).radius(radius)),
        CellLook::Empty => Some(RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(cx.hairline(), cx.ink(st.track_ground))),
        CellLook::Own | CellLook::Nothing => None,
    }
}

fn row(l: &MatrixLayout, p: &PlacedRow, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    let rk = p.key.as_str();
    let k = |part: &'static str| Key::of(("heat-matrix", rk, part));
    let radius = cell_radius(cx);
    let row_band = (p.y, g.ch);
    enter_slot(out, row_slot(rk), c.heads);
    if let Some((r, a)) = &p.art {
        flag(out, k("art"), *r, a, cx);
    }
    if let Some((x, t, ink)) = &p.name {
        out.b.text(k("name"), Point::new(x.round(), baseline(row_band.0, row_band.1, t)), t, *ink);
    }
    let head = Rect::new(g.body.x0, p.y, g.grid.x0, p.y + g.ch);
    out.area(MatrixTarget::Row(p.key.clone()), head);
    out.area(MatrixTarget::Remove(p.key.clone()), Rect::from_size(p.remove.x0, p.y + p.remove.y0, p.remove.width(), p.remove.height()));
    let row_node = Node::new(k("node"), Role::Row, head).name(p.spoken.0.clone()).value(p.spoken.1.clone(), p.spoken.2.clone());
    out.b.node_in(row_node, table_key());
    if let (Some(m), Some(clip)) = (&p.margin, c.margin) {
        let cl = out.b.clip(clip);
        out.b.set_clip(cl);
        if let Some((x, t)) = &m.text {
            out.b.text(k("margin-text"), Point::new(x.round(), baseline(row_band.0, row_band.1, t)), t, cx.ink(st.name_ink));
        }
        out.area(MatrixTarget::Margin(p.key.clone()), Rect::new(clip.x0, p.y, clip.x1, p.y + g.ch));
    }
    for cell in &p.cells {
        let ck = Key::of(("heat-matrix", rk, "cell", &*cell.column));
        let within = cell_slot(rk, &cell.column);
        enter_slot(out, within, c.cells);
        let target = MatrixTarget::Cell(p.key.clone(), cell.column.clone());
        if let Some(style) = cell_style(&cell.look, l, radius, cx) {
            if let CellLook::Ramp { t } = cell.look {
                out.eased(Eased::shade(ck.child("eased"), within, t));
                out.b.rect(ck, cell.rect, &style);
                out.b.select_slot(within);
            } else {
                out.b.rect(ck, cell.rect, &style);
            }
        }
        match cell.look {
            CellLook::Own => legend::own_mark(out, ck, cell.rect, radius, cx),
            CellLook::Missing => legend::missing_hatch(out, ck.child("hatch"), cell.rect, radius, cx),
            _ => {}
        }
        out.area(target, cell.rect);
        if cell.partial {
            let d = st.own_dot;
            let dot = Rect::from_size((cell.rect.x1 - d - st.cell_gap).round(), (cell.rect.y0 + st.cell_gap).round(), d, d);
            out.b.rect(ck.child("partial"), dot, &RectStyle::fill(cx.ink(st.partial_mark)).radius(d));
        }
        if let Some((tx, text, ink)) = &cell.label {
            out.b.text(ck.child("label"), Point::new(*tx, baseline(cell.rect.y0, cell.rect.height(), text)), text, *ink);
        }
        let node = Node::new(ck.child("node"), if cell.drills { Role::Button } else { Role::Cell }, cell.rect).name(cell.name.clone()).value(cell.printed.clone(), cell.spoken.clone());
        out.b.node_in(node, table_key());
    }
    leave(out);
}

fn row_y(model: &MatrixModel, l: &MatrixLayout, row: &widget_core::model::RowKey) -> Option<f32> {
    l.row_top(model, row)
}

fn col_x(model: &MatrixModel, l: &MatrixLayout, column: &str) -> Option<f32> {
    l.column_left(model, column)
}

fn lit(model: &MatrixModel, l: &MatrixLayout, target: &MatrixTarget) -> (Option<f32>, Option<f32>) {
    match target {
        MatrixTarget::Column(c) => (None, col_x(model, l, c)),
        MatrixTarget::Cell(r, c) => (row_y(model, l, r), col_x(model, l, c)),
        MatrixTarget::Row(r) | MatrixTarget::Margin(r) | MatrixTarget::Remove(r) => (row_y(model, l, r), None),
        MatrixTarget::Add | MatrixTarget::Part(_) | MatrixTarget::Legend(_) => (None, None),
    }
}

fn lift(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let g = &l.geo;
    let Some(d) = state.drag.as_ref().filter(|d| d.drag.moved) else { return };
    let key = Key::of(("heat-matrix", "lift"));
    if d.across {
        if let Some(x) = col_x(model, l, d.drag.key.as_str()) {
            enter(out, "cols", Rect::new(g.grid.x0, g.top, g.grid.x1, g.grid.y1));
            lift_plate(out, key, Rect::new(x, g.top, x + g.cw, g.grid.y1), cx);
        }
    } else if let Some(y) = row_y(model, l, &d.drag.key) {
        enter(out, "heads", c.rows);
        lift_plate(out, key, Rect::new(g.body.x0, y, c.rows.x1, y + g.ch), cx);
    }
    leave(out);
}

fn under(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    let radius = cell_radius(cx);
    if state.dragging() {
        return;
    }
    let shown = [(state.list.pinned.clone(), st.selected_band), (state.list.hover.clone().filter(|h| state.list.pinned.as_ref() != Some(h)), st.hover_band)];
    for (n, (target, role)) in shown.iter().enumerate() {
        let Some(t) = target.as_ref() else { continue };
        let colour = cx.ink(*role);
        let k = Key::of(("heat-matrix", "hover-band", n));
        let (y, x) = lit(model, l, t);
        let edge = (n == 0).then(|| RectStyle::fill(cx.ink(st.selected_edge_mark)));
        if let Some(y) = y {
            enter(out, "heads", c.rows);
            out.b.rect(k.child("across"), Rect::new(g.body.x0, y, c.rows.x1, y + g.ch), &RectStyle::fill(colour).radius(radius));
            if let Some(edge) = &edge {
                out.b.rect(k.child("edge"), Rect::new(g.body.x0, y, g.body.x0 + st.selected_edge, y + g.ch), edge);
            }
        }
        if let Some(x) = x {
            enter(out, "cells", c.cells);
            out.b.rect(k.child("down"), Rect::new(x, l.scroll_y, x + g.cw, l.scroll_y + g.grid.height()), &RectStyle::fill(colour));
            enter(out, "cols", c.cols);
            out.b.rect(k.child("top"), Rect::new(x, g.top, x + g.cw, g.grid.y0), &RectStyle::fill(colour).radius(radius).corners(Corners::ROUND_TOP));
            if let Some(edge) = &edge {
                out.b.rect(k.child("top edge"), Rect::new(x, g.top, x + g.cw, g.top + st.selected_edge), edge);
            }
        }
    }
    leave(out);
}

fn over(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    let radius = cell_radius(cx);
    let half = f32::midpoint(st.cell_gap, 0.0);
    let cell_rect = |row: &widget_core::model::RowKey, column: &str| {
        let (y, x) = (row_y(model, l, row)?, col_x(model, l, column)?);
        Some(Rect::new(x + half, y + half, x + g.cw - half, y + g.ch - half))
    };
    for (n, t) in [&state.list.pinned, &state.list.hover].iter().enumerate() {
        if let Some(MatrixTarget::Cell(row, column)) = t
            && let Some(r) = cell_rect(row, column)
        {
            enter(out, "cells", c.cells);
            let ink = cx.ink(st.hover_mark).with_alpha(st.hover_mark_opacity);
            out.b.rect(Key::of(("heat-matrix", "outline", n)), r, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(st.hover_stroke, ink));
        }
    }
    if !state.dragging()
        && let Some(row) = state.list.hover.as_ref().and_then(MatrixTarget::row)
        && let Some(p) = l.placed(row)
    {
        enter(out, "heads", c.heads);
        let rect = Rect::from_size(p.remove.x0, p.y + p.remove.y0, p.remove.width(), p.remove.height());
        let hot = state.list.hover == Some(MatrixTarget::Remove(row.clone()));
        let ink = if hot { cx.ink(st.name_ink) } else { cx.ink(st.muted_ink) };
        icons::draw(out, Key::of(("heat-matrix", "remove")), rect, Icon::Close, ink);
        out.b.node_in(Node::new(Key::of(("heat-matrix", "remove-node")), Role::Button, rect).name(format!("{REMOVE} {}", p.spoken.0)), table_key());
    }
    if state.list.keyboard
        && let Some(t) = &state.list.focus
    {
        match t {
            MatrixTarget::Cell(row, column) => {
                if let Some(r) = cell_rect(row, column) {
                    enter(out, "cells", c.cells);
                    focus_ring(out, Key::of(("heat-matrix", "focus")), r, cx);
                }
            }
            MatrixTarget::Row(row) | MatrixTarget::Margin(row) | MatrixTarget::Remove(row) => {
                if let Some(y) = row_y(model, l, row) {
                    enter(out, "heads", c.heads);
                    focus_ring(out, Key::of(("heat-matrix", "focus")), Rect::new(g.body.x0, y, g.grid.x0, y + g.ch), cx);
                }
            }
            MatrixTarget::Column(_) | MatrixTarget::Add | MatrixTarget::Part(_) | MatrixTarget::Legend(_) => {}
        }
    }
    leave(out);
}
