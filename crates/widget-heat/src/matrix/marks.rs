use scene_marks::{Color, Corners, Key, Node, Paint, Point, Reach, Rect, RectStyle, Role};
use widget_core::art::art;
use widget_core::ctx::{Ctx, baseline};
use widget_core::states::{Nothing, nothing};
use widget_core::out::{Eased, Moving, Out};
use widget_core::paint::{focus_ring, ramp_id};

use crate::legend;
use crate::matrix::layout::{CellLook, MatrixLayout, MatrixState, MatrixTarget, PlacedRow, ramp_kind};
use crate::matrix::model::MatrixModel;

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
}

fn clips(l: &MatrixLayout) -> Clips {
    let g = &l.geo;
    Clips {
        cells: g.grid,
        heads: Rect::new(g.body.x0, g.grid.y0, g.grid.x0, g.grid.y1),
        cols: Rect::new(g.grid.x0, g.top, g.grid.x1, g.grid.y0),
        margin: g.margin,
    }
}

fn enter(out: &mut Out<MatrixTarget>, name: &'static str, clip: Rect) {
    let s = out.b.select_slot(slot(name));
    out.b.set_slot(s);
    let c = out.b.clip(clip);
    out.b.set_clip(c);
}

fn leave(out: &mut Out<MatrixTarget>) {
    let s = out.b.select_slot(body_slot());
    out.b.set_slot(s);
    out.b.set_clip(scene_marks::ClipId::WIDGET);
}

fn cell_radius(l: &MatrixLayout, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.heat_matrix;
    if l.geo.wide { st.wide_cell_radius } else { cx.radius(st.cell_radius) }
}

pub fn marks(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let g = &l.geo;
    if l.visible.is_empty() || model.columns.is_empty() {
        let said = Nothing { said: model.spec.0.empty.as_deref(), ranked: false };
        nothing("heat-matrix", model.hour, &said, g.body, cx, out);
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
    let name = model.spec.0.corner.as_deref().unwrap_or_default();
    out.clock(model.hour);
    out.node(Node::new(table_key(), Role::Table, g.grid).name(name).clocked());
    out.group(Key::of(("heat-matrix", "chrome")), l.chrome, |out| chrome(l, cx, out));
    out.group(Key::of(("heat-matrix", "under")), l.overlay, |out| under(model, l, state, &c, cx, out));
    out.group(Key::of(("heat-matrix", "columns")), l.heads, |out| columns(l, &c, cx, out));
    for p in &l.visible {
        out.group(Key::of(("heat-matrix", "row", p.key.as_str())), p.stamp, |out| row(l, p, &c, cx, out));
    }
    out.group(Key::of(("heat-matrix", "over")), l.overlay, |out| over(model, l, state, &c, cx, out));
}

fn chrome(l: &MatrixLayout, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    leave(out);
    let head = (g.top + g.band_h + g.col_name_h, g.col_head_h);
    let muted = cx.ink(st.muted_ink);
    if let Some((x, t)) = &l.corner {
        out.b.text(Key::of(("heat-matrix", "corner")), Point::new(*x, baseline(head.0, head.1, t)), t, muted);
    }
    if let Some((x, t)) = &l.margin_head {
        out.b.text(Key::of(("heat-matrix", "margin-head")), Point::new(x.round(), baseline(head.0, head.1, t)), t, muted);
    }
    if !g.wide && (!l.visible.is_empty() || !l.columns.is_empty()) {
        let rule = cx.ink(st.head_rule);
        out.b.rect(Key::of(("heat-matrix", "head-rule")), Rect::new(g.body.x0, g.grid.y0 - cx.hairline(), g.body.x1, g.grid.y0), &RectStyle::fill(rule));
        out.b.rect(Key::of(("heat-matrix", "gutter-rule")), Rect::new(g.grid.x0 - cx.hairline(), g.top, g.grid.x0, g.grid.y1), &RectStyle::fill(rule));
    }
    if let Some(leg) = g.legend {
        let rule = match g.placed {
            widget_core::legend_at::LegendAt::Top => Some(leg.y1 - cx.hairline()),
            widget_core::legend_at::LegendAt::Bottom => Some(leg.y0),
            widget_core::legend_at::LegendAt::Side => None,
        };
        if let Some(y) = rule {
            out.b.rect(Key::of(("heat-matrix", "legend-rule")), Rect::new(g.body.x0, y, g.body.x1, y + cx.hairline()), &RectStyle::fill(cx.ink(st.legend_rule)));
        }
    }
    legend::draw(out, Key::of(("heat-matrix", "legend")), &l.legend_marks.marks, cx);
    for (rect, id, hidden) in &l.legend_marks.hits {
        out.area(MatrixTarget::Legend(id.clone()), *rect);
        let label = l.legend.entries.iter().find(|e| e.id.as_ref() == Some(id)).map_or(if *hidden { crate::legend::MORE } else { widget_core::paint::FEWER }, |e| e.label.as_str());
        out.node(widget_core::legend_toggle::node(Key::of(("heat-matrix", "legend-entry", &**id)), *rect, label, *hidden));
    }
}

fn columns(l: &MatrixLayout, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    enter(out, "cols", c.cols);
    let name_band = (g.top + g.band_h, g.col_name_h);
    let head = (g.top + g.band_h + g.col_name_h, g.col_head_h);
    for p in &l.columns {
        let k = Key::of(("heat-matrix", "col", &*p.key));
        if let Some((x, t, ink)) = &p.label {
            out.b.text(k.child("label"), Point::new(*x, baseline(name_band.0, name_band.1, t)), t, *ink);
        }
        if let Some((r, a)) = &p.art {
            art(out, k.child("art"), *r, a, st.flag_radius, cx);
        }
        if let Some((x, t, ink)) = &p.code {
            out.b.text(k.child("code"), Point::new(*x, baseline(head.0, head.1, t)), t, *ink);
        }
        if let Some((r, colour)) = &p.stripe {
            out.b.rect(k.child("stripe"), *r, &RectStyle::fill(*colour));
        }
        let rect = Rect::new(p.x, g.top + g.band_h, p.x + g.cw, g.grid.y0);
        out.area(MatrixTarget::Column(p.key.clone()), rect);
        out.b.node_in(Node::new(k.child("node"), Role::ColumnHeader, rect).name(p.name.clone()), table_key());
    }
    let muted = cx.ink(st.muted_ink);
    for (i, b) in l.bands.iter().enumerate() {
        let k = Key::of(("heat-matrix", "band", i, b.x0.to_bits()));
        if let Some((x, t)) = &b.label {
            out.b.text(k.child("label"), Point::new(*x, baseline(g.top, g.band_h, t)), t, muted);
        }
        if b.divider {
            let line = Rect::new(b.x0, g.top, b.x0 + cx.hairline(), g.grid.y1);
            out.b.rect(k.child("divider"), line, &RectStyle::fill(cx.ink(st.group_divider)));
        }
    }
    leave(out);
}

fn cell_style(look: &CellLook, l: &MatrixLayout, radius: f32, cx: &Ctx<'_>) -> Option<RectStyle> {
    match look {
        CellLook::Ramp { t, .. } => Some(RectStyle::paint(Paint::Ramp { ramp: ramp_id(ramp_kind(l)), t: *t, alpha: 1.0 }).radius(radius)),
        CellLook::Fill(colour) => Some(RectStyle::fill(*colour).radius(radius)),
        CellLook::Track => Some(RectStyle::fill(cx.ink(cx.styles.heat_matrix.track_ground)).radius(radius)),
        CellLook::Missing => Some(RectStyle::fill(cx.ink(cx.styles.missing.hatch_ground)).radius(radius)),
        CellLook::Nothing => None,
    }
}

fn row(l: &MatrixLayout, p: &PlacedRow, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    let rk = p.key.as_str();
    let k = |part: &'static str| Key::of(("heat-matrix", rk, part));
    let radius = cell_radius(l, cx);
    let row_band = (p.y, g.ch);
    enter(out, "heads", c.heads);
    if p.divider {
        out.b.rect(k("divider"), Rect::new(g.body.x0, p.y, g.grid.x0, p.y + cx.hairline()), &RectStyle::fill(cx.ink(st.group_divider)));
    }
    if let Some((r, a)) = &p.art {
        art(out, k("art"), *r, a, st.flag_radius, cx);
    }
    if let Some((x, t, ink)) = &p.name {
        out.b.text(k("name"), Point::new(x.round(), baseline(row_band.0, row_band.1, t)), t, *ink);
    }
    if let Some((r, colour)) = &p.stripe {
        out.b.rect(k("stripe"), *r, &RectStyle::fill(*colour));
    }
    out.area(MatrixTarget::Row(p.key.clone()), p.head);
    let row_node = Node::new(k("node"), Role::Row, p.head).name(p.spoken.0.clone()).value(p.spoken.1.clone(), p.spoken.2.clone());
    out.b.node_in(row_node, table_key());
    if let (Some(m), Some(clip)) = (&p.margin, c.margin) {
        let cl = out.b.clip(clip);
        out.b.set_clip(cl);
        if let Some(b) = m.bar {
            out.b.rect(k("margin-bar"), b, &RectStyle::fill(cx.ink(st.margin_mark)).radius(f32::midpoint(st.margin_bar_height, 0.0)).corners(Corners::ROUND_RIGHT));
        }
        if let Some((x, t)) = &m.text {
            out.b.text(k("margin-text"), Point::new(x.round(), baseline(row_band.0, row_band.1, t)), t, cx.ink(st.name_ink));
        }
        out.area(MatrixTarget::Margin(p.key.clone()), m.rect);
    }
    enter(out, "cells", c.cells);
    if p.divider {
        let x0 = l.cols.0 as f32 * g.cw;
        let x1 = l.cols.1 as f32 * g.cw;
        out.b.rect(k("cell-divider"), Rect::new(x0, p.y, x1, p.y + cx.hairline()), &RectStyle::fill(cx.ink(st.group_divider)));
    }
    for cell in &p.cells {
        let ck = Key::of(("heat-matrix", rk, "cell", &*cell.column));
        let target = MatrixTarget::Cell(p.key.clone(), cell.column.clone());
        if matches!(cell.look, CellLook::Nothing) {
            out.area(target, cell.rect);
        } else {
            out.owned(target, Reach::EXACT, |out| {
                if let Some(style) = cell_style(&cell.look, l, radius, cx) {
                    let shade = match cell.look {
                        CellLook::Ramp { t } => Some(t),
                        _ => None,
                    };
                    if let Some(t) = shade {
                        out.eased(Eased::shade(ck.child("eased"), slot("cells"), t));
                    }
                    out.b.rect(ck, cell.rect, &style);
                    if shade.is_some() {
                        out.b.select_slot(slot("cells"));
                    }
                }
                if cell.look == CellLook::Missing {
                    legend::missing_hatch(out, ck.child("hatch"), cell.rect, radius, cx);
                }
            });
        }
        if let Some((tx, text, ink)) = &cell.label {
            out.b.text(ck.child("label"), Point::new(*tx, baseline(cell.rect.y0, cell.rect.height(), text)), text, *ink);
        }
        if cell.own {
            out.b.rect(ck.child("own"), cell.rect, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(st.own_stroke, cx.ink(st.own_line)));
        }
        let node = Node::new(ck.child("node"), Role::Cell, cell.rect).name(cell.name.clone()).value(cell.printed.clone(), cell.spoken.clone());
        out.b.node_in(node, table_key());
    }
    if let Some((x, t, _)) = &p.trailing {
        out.b.text(k("trailing"), Point::new(x.round(), baseline(row_band.0, row_band.1, t)), t, cx.ink(st.muted_ink));
    }
    leave(out);
}

fn col_band(model: &MatrixModel, l: &MatrixLayout, column: &std::sync::Arc<str>) -> Option<(Rect, Rect)> {
    let g = &l.geo;
    let x = model.columns.position(&widget_core::model::RowKey(column.clone()))? as f32 * g.cw;
    Some((
        Rect::new(x, l.scroll_y, x + g.cw, l.scroll_y + g.grid.height()),
        Rect::new(x, g.top + g.band_h, x + g.cw, g.grid.y0),
    ))
}

fn band_rects(model: &MatrixModel, l: &MatrixLayout, target: &MatrixTarget) -> Option<(Rect, Rect, Option<Rect>, Option<(Rect, Rect)>)> {
    let g = &l.geo;
    let r = model.rows.position(target.row()?)? as f32;
    let y = r * g.ch;
    let head = Rect::new(g.body.x0, y, g.grid.x0, y + g.ch);
    let across = Rect::new(l.scroll_x, y, l.scroll_x + g.grid.width(), y + g.ch);
    let margin = g.margin.map(|m| Rect::new(m.x0, y, m.x1, y + g.ch));
    let column = match target {
        MatrixTarget::Cell(_, c) => col_band(model, l, c),
        _ => None,
    };
    Some((head, across, margin, column))
}

fn under(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let rows = l.rows(model);
    let shown = [(state.list.pinned.clone(), st.selected_band), (state.list.hover.clone().filter(|h| state.list.pinned.as_ref() != Some(h)), st.hover_band)];
    for (n, (target, role)) in shown.iter().enumerate() {
        let Some(t) = target.as_ref().filter(|t| widget_core::Rows::position(&rows, t).is_some()) else { continue };
        let colour = cx.ink(*role);
        let style = RectStyle::fill(colour);
        let k = Key::of(("heat-matrix", "hover-band", n));
        if let MatrixTarget::Column(col) = t {
            if let Some((down, top)) = col_band(model, l, col) {
                enter(out, "cells", c.cells);
                out.b.rect(k.child("down"), down, &style);
                enter(out, "cols", c.cols);
                out.b.rect(k.child("top"), top, &RectStyle::fill(colour).radius(st.wide_cell_radius).corners(Corners::ROUND_TOP));
            }
            continue;
        }
        let Some((head, across, margin, column)) = band_rects(model, l, t) else { continue };
        let left_pill = RectStyle::fill(colour).radius(st.wide_cell_radius).corners(Corners::ROUND_LEFT);
        let right_pill = RectStyle::fill(colour).radius(st.wide_cell_radius).corners(Corners::ROUND_RIGHT);
        enter(out, "heads", c.heads);
        out.b.rect(k.child("head"), head, &left_pill);
        if let (Some(mr), Some(mc)) = (margin, c.margin) {
            let cl = out.b.clip(mc);
            out.b.set_clip(cl);
            out.b.rect(k.child("margin"), mr, &right_pill);
        }
        enter(out, "cells", c.cells);
        out.b.rect(k.child("across"), across, if margin.is_some() { &style } else { &right_pill });
        if let Some((down, top)) = column {
            out.b.rect(k.child("down"), down, &style);
            enter(out, "cols", c.cols);
            out.b.rect(k.child("top"), top, &RectStyle::fill(colour).radius(st.wide_cell_radius).corners(Corners::ROUND_TOP));
        }
    }
    leave(out);
}

fn over(model: &MatrixModel, l: &MatrixLayout, state: &MatrixState, c: &Clips, cx: &Ctx<'_>, out: &mut Out<MatrixTarget>) {
    let st = &cx.styles.heat_matrix;
    let g = &l.geo;
    let rows = l.rows(model);
    let radius = cell_radius(l, cx);
    let valid = |t: &Option<MatrixTarget>| t.clone().filter(|t| widget_core::Rows::position(&rows, t).is_some());
    let half = f32::midpoint(st.cell_gap, 0.0);
    let cell_rect = |row: &widget_core::model::RowKey, column: &str| {
        let r = model.rows.position(row)? as f32;
        let x = model.columns.position(&widget_core::model::RowKey::from(column))? as f32 * g.cw;
        let y = r * g.ch;
        Some(Rect::new(x + half, y + half, x + g.cw - half, y + g.ch - half))
    };
    for (n, t) in [valid(&state.list.pinned), valid(&state.list.hover)].iter().enumerate() {
        if let Some(MatrixTarget::Cell(row, column)) = t
            && let Some(r) = cell_rect(row, column)
        {
            enter(out, "cells", c.cells);
            let ink = cx.ink(st.hover_mark).with_alpha(st.hover_mark_opacity);
            out.b.rect(Key::of(("heat-matrix", "outline", n)), r, &RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(st.hover_stroke, ink));
        }
    }
    if state.list.keyboard
        && let Some(t) = valid(&state.list.focus)
    {
        match &t {
            MatrixTarget::Cell(row, column) => {
                if let Some(r) = cell_rect(row, column) {
                    enter(out, "cells", c.cells);
                    focus_ring(out, Key::of(("heat-matrix", "focus")), r, cx);
                }
            }
            MatrixTarget::Row(row) | MatrixTarget::Margin(row) => {
                if let Some((head, ..)) = band_rects(model, l, &MatrixTarget::Row(row.clone())) {
                    enter(out, "heads", c.heads);
                    focus_ring(out, Key::of(("heat-matrix", "focus")), head, cx);
                }
            }
            MatrixTarget::Column(_) | MatrixTarget::Legend(_) => {}
        }
    }
    leave(out);
}
