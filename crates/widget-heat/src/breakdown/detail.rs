use scene_marks::{Corners, Key, Rect, Stamp};
use widget_core::{Format, Value};

use crate::breakdown::facts;
use crate::breakdown::layout::{BreakdownLayout, Cx, Entry, Ink, ListArea, ListRow, Mark, Size, text_mark};
use crate::breakdown::level::Piece;
use crate::breakdown::model::{Detail, DetailCell, DetailTable, Pair};

pub const RATIO: &str = "Ratio";

fn shown(c: &Cx<'_, '_>, d: &Detail) -> bool {
    match d {
        Detail::Table(t) => !t.roomy || c.size >= Size::Medium || c.level.parts.is_empty(),
        Detail::Pair(_) => true,
    }
}

pub fn height(c: &Cx<'_, '_>, d: &Detail, _width: f32, room: f32, alone: bool) -> f32 {
    if !shown(c, d) {
        return 0.0;
    }
    let st = &c.cx.styles.breakdown;
    let want = match d {
        Detail::Table(t) => {
            let note = if t.note.is_some() { st.detail_row_height * st.detail_note_ratio } else { 0.0 };
            st.detail_gap + st.detail_head_height + st.detail_row_height * t.rows.len().max(1) as f32 + note
        }
        Detail::Pair(_) => st.detail_gap + st.detail_head_height + st.pair_height,
    };
    if alone { room } else { want.min(room * st.detail_room_ratio) }
}

fn cell_text(c: &Cx<'_, '_>, cell: &DetailCell) -> (String, bool) {
    let format = &Format::Integer;
    let fig = |v: &Value| {
        let f = facts::figure(v, format, c.compact());
        if f.look.is_missing() { (facts::MISSING.to_owned(), true) } else { (f.drawn, false) }
    };
    match cell {
        DetailCell::Text(t) => {
            let f = facts::name_of(t);
            (f.drawn, f.look.is_missing())
        }
        DetailCell::Figure(v) => fig(v),
        DetailCell::Of(a, b) => {
            let (x, mx) = fig(a);
            let (y, my) = fig(b);
            (format!("{x} / {y}"), mx && my)
        }
        DetailCell::Efficiency(v) => match v.measured() {
            Some(f) => (widget_core::format::format_whole_percent(f.approx_f64()), false),
            None => (facts::MISSING.to_owned(), true),
        },
    }
}

pub(super) fn table(c: &Cx<'_, '_>, t: &DetailTable, rect: Rect, marks: &mut Vec<Mark>, leaf: Option<&mut BreakdownLayout>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let k = |s: &'static str| Key::of(("breakdown", "detail", s));
    let mut top = rect.y0;
    if leaf.is_none() {
        let y = top + f32::midpoint(st.detail_gap, 0.0);
        marks.push(Mark::Line { key: k("rule"), from: scene_marks::Point::new(rect.x0, y), to: scene_marks::Point::new(rect.x1, y), width: cx.hairline(), colour: cx.ink(st.rule) });
        top += st.detail_gap;
    }
    let ncols = t.columns.len();
    if ncols == 0 {
        return;
    }
    let texts: Vec<Vec<(String, bool)>> = t.rows.iter().map(|row| row.iter().map(|cell| cell_text(c, cell)).collect()).collect();
    let mut widths = vec![0.0f32; ncols];
    for (i, col) in t.columns.iter().enumerate() {
        widths[i] = cx.text.width(&col.head, &cx.ty(st.detail_head_font));
    }
    for (row, cells) in texts.iter().zip(&t.rows) {
        for (i, ((text, _), cell)) in row.iter().zip(cells).enumerate().take(ncols) {
            let extra = if matches!(cell, DetailCell::Efficiency(_)) { st.efficiency_width + st.efficiency_gap } else { 0.0 };
            let unit = t.columns[i].unit.as_deref().map_or(0.0, |u| cx.text.width(&format!(" {u}"), &cx.ty(st.detail_figure_font)));
            widths[i] = widths[i].max(cx.text.width(text, &cx.ty(st.detail_figure_font)) + extra + unit);
        }
    }
    widths[0] = widths[0].max(st.detail_name_min);
    let spare = (rect.width() - widths.iter().sum::<f32>() - st.value_gap * (ncols - 1) as f32).max(0.0);
    let gap = st.value_gap + (spare / (ncols - 1).max(1) as f32).floor();
    let mut right = rect.x1;
    let mut xs = vec![(0.0f32, 0.0f32); ncols];
    for i in (1..ncols).rev() {
        let w = widths[i];
        if right - w - gap < rect.x0 + st.detail_name_min {
            break;
        }
        xs[i] = (right - w, right);
        right -= w + gap;
    }
    xs[0] = (rect.x0, right.max(rect.x0));
    let visible: Vec<bool> = (0..ncols).map(|i| i == 0 || xs[i].1 > xs[i].0).collect();
    let head_h = st.detail_head_height;
    let title = cx.fit_label(&t.title, st.detail_head_font, (xs[0].1 - xs[0].0).max(0.0));
    marks.push(text_mark(k("title"), rect.x0, top, head_h, title, ink.tertiary));
    for (i, col) in t.columns.iter().enumerate().skip(1) {
        if !visible[i] {
            continue;
        }
        let h = cx.shape(&col.head, st.detail_head_font, None);
        let x = if col.end { xs[i].1 - h.width } else { xs[i].0 };
        marks.push(text_mark(k("head").child(i), x, top, head_h, h, ink.tertiary));
    }
    let mut y = top + head_h;
    let row_h = st.detail_row_height;
    // At the end of a drill-down the table owns the body. Keep the column
    // headings fixed and use the same scroll rail as the breakdown list.
    let mut scrolling = leaf.map(|layout| {
        let rect = rect.with_y(y.min(rect.y1), rect.y1);
        let extent = texts.len() as f32 * row_h;
        let track = widget_core::list::pitch(row_h, extent, rect.height());
        let scroll = track.clamp(c.state.list.scroll.at());
        let list = layout.list.insert(ListArea { rect, extent, scroll, whole: track.window(scroll), rows: Vec::new(), cut: Vec::new() });
        y = 0.0;
        (&mut layout.entries, list)
    });
    for (r, (row, cells)) in texts.iter().zip(&t.rows).enumerate() {
        let start = marks.len();
        let offset = r as f32 * row_h;
        if let Some((entries, list)) = &mut scrolling {
            let piece = Piece::Row(widget_core::model::RowKey::new(format!("~detail:{r}")));
            let name = row.first().map(|v| v.0.clone()).unwrap_or_default();
            entries.push(Entry { piece, name, span: (offset, row_h) });
            if offset + row_h < list.scroll || offset > list.scroll + list.whole {
                continue;
            }
        } else if y + row_h > rect.y1 + st.fit_slack {
            break;
        }
        for (i, ((text, missing), cell)) in row.iter().zip(cells).enumerate().take(ncols) {
            if !visible[i] {
                continue;
            }
            let (x0, x1) = xs[i];
            let colour = if *missing { ink.tertiary } else if i == 0 { ink.primary } else { ink.secondary };
            let font = if i == 0 { st.detail_font } else { st.detail_figure_font };
            let unit = t.columns[i].unit.as_deref().filter(|_| !missing).map(|u| format!(" {u}")).unwrap_or_default();
            let shaped = cx.fit_label(&format!("{text}{unit}"), font, (x1 - x0).max(0.0));
            let tw = shaped.width;
            let tx = if t.columns[i].end { x1 - tw } else { x0 };
            if let DetailCell::Efficiency(v) = cell
                && let Some(f) = v.measured()
            {
                let bw = st.efficiency_width;
                let bh = st.efficiency_height;
                let bx = tx - bw - st.efficiency_gap;
                let by = (y + f32::midpoint(row_h, 0.0) - f32::midpoint(bh, 0.0)).round();
                let frac = (f.approx_f64() as f32).clamp(0.0, 1.0);
                marks.push(Mark::Fill { key: k("eff track").child(r), rect: Rect::from_size(bx, by, bw, bh), colour: cx.ink(st.track_ground), radius: bh, corners: Corners::ROUND });
                marks.push(Mark::Fill { key: k("eff").child(r), rect: Rect::from_size(bx, by, bw * frac, bh), colour: ink.secondary, radius: bh, corners: Corners::ROUND });
            }
            marks.push(text_mark(k("cell").child((r, i)), tx, y, row_h, shaped, colour));
        }
        if let Some((entries, list)) = &mut scrolling {
            let entry = &entries[r];
            let value = row.iter().zip(&t.columns).skip(1)
                .filter(|((s, _), _)| !s.is_empty())
                .map(|((s, _), col)| format!("{} {s}", col.head))
                .collect::<Vec<_>>().join(", ");
            let bounds = rect.with_y(0.0, row_h);
            marks.push(Mark::Said { key: k("detail row").child(r), rect: bounds, name: entry.name.clone(), value, amount: String::new() });
            list.rows.push(ListRow {
                piece: entry.piece.clone(), top: offset, height: row_h, marks: marks.split_off(start), stamp: Stamp::fresh(),
                slot: k("slot").child(r), group: k("group").child(r), place: u32::try_from(r).unwrap_or(u32::MAX),
            });
        } else {
            y += row_h;
        }
    }
    if let Some(note) = &t.note
        && y + row_h * st.detail_note_ratio <= rect.y1 + st.fit_slack
    {
        let n = cx.fit_label(note, st.foot_font, rect.width());
        marks.push(text_mark(k("note"), rect.x0, y, row_h * st.detail_note_ratio, n, ink.tertiary));
    }
}

fn pair(c: &Cx<'_, '_>, p: &Pair, rect: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let k = |s: &'static str| Key::of(("breakdown", "pair", s));
    let top = rect.y0 + st.detail_gap;
    let head_h = st.detail_head_height;
    let l = cx.shape(&p.left, st.detail_head_font, None);
    marks.push(text_mark(k("left head"), rect.x0, top, head_h, l, ink.tertiary));
    let ratio_w = cx.text.width("00.00", &cx.ty(st.detail_figure_font)).max(cx.text.width(RATIO, &cx.ty(st.detail_head_font)));
    let rh = cx.shape(RATIO, st.detail_head_font, None);
    marks.push(text_mark(k("ratio head"), rect.x1 - rh.width, top, head_h, rh, ink.tertiary));
    let plot_x1 = rect.x1 - ratio_w - st.value_gap;
    let r = cx.shape(&p.right, st.detail_head_font, None);
    marks.push(text_mark(k("right head"), plot_x1 - r.width, top, head_h, r, ink.tertiary));
    let y = top + head_h;
    let row = st.pair_height;
    let taken = p.taken.measured().map(widget_core::Fixed::approx_f64);
    let dealt = p.dealt.measured().map(widget_core::Fixed::approx_f64);
    let most = taken.unwrap_or(0.0).max(dealt.unwrap_or(0.0));
    let centre = f32::midpoint(rect.x0, plot_x1);
    let fig = |v: &Value| {
        let f = facts::figure(v, &c.model.spec.0.format, c.compact());
        if f.look.is_missing() { facts::MISSING.to_owned() } else { f.drawn }
    };
    let tf = cx.shape(&fig(&p.taken), st.detail_figure_font, None);
    let df = cx.shape(&fig(&p.dealt), st.detail_figure_font, None);
    let half = (centre - rect.x0 - tf.width - st.pair_figure_gap).min(plot_x1 - centre - df.width - st.pair_figure_gap).max(0.0);
    let bh = st.pair_bar_height;
    let by = (y + f32::midpoint(row, 0.0) - f32::midpoint(bh, 0.0)).round();
    if most > 0.0 {
        if let Some(t) = taken {
            let w = (t / most) as f32 * half;
            marks.push(Mark::Fill { key: k("left"), rect: Rect::new(centre - w, by, centre, by + bh), colour: cx.ink(st.left_mark), radius: st.swatch_radius, corners: Corners::ROUND_LEFT });
            marks.push(text_mark(k("left figure"), centre - w - st.pair_figure_gap - tf.width, y, row, tf, ink.primary));
        }
        if let Some(d) = dealt {
            let w = (d / most) as f32 * half;
            marks.push(Mark::Fill { key: k("right"), rect: Rect::new(centre, by, centre + w, by + bh), colour: cx.ink(st.right_mark), radius: st.swatch_radius, corners: Corners::ROUND_RIGHT });
            marks.push(text_mark(k("right figure"), centre + w + st.pair_figure_gap, y, row, df, ink.primary));
        }
    }
    let (text, colour) = match facts::ratio(&p.dealt, &p.taken, None) {
        Some(text) => (text, if dealt >= taken { cx.ink(st.good_ink) } else { cx.ink(st.bad_ink) }),
        None => (facts::MISSING.to_owned(), ink.tertiary),
    };
    let rt = cx.shape(&text, st.detail_figure_font, None);
    marks.push(text_mark(k("ratio"), rect.x1 - rt.width, y, row, rt, colour));
}

fn draw_one(c: &Cx<'_, '_>, d: &Detail, rect: Rect, marks: &mut Vec<Mark>) {
    if !shown(c, d) || rect.height() <= 0.0 {
        return;
    }
    match d {
        Detail::Table(t) => table(c, t, rect, marks, None),
        Detail::Pair(p) => pair(c, p, rect, marks),
    }
}

pub fn wanted(c: &Cx<'_, '_>, ds: &[&Detail], width: f32) -> f32 {
    ds.iter().map(|d| height(c, d, width, f32::INFINITY, false)).sum()
}

pub fn heights(c: &Cx<'_, '_>, ds: &[&Detail], width: f32, room: f32, alone: bool) -> f32 {
    if ds.is_empty() {
        return 0.0;
    }
    let want = wanted(c, ds, width);
    if alone { room } else { want.min(room * c.cx.styles.breakdown.detail_room_ratio) }
}

pub fn draw(c: &Cx<'_, '_>, ds: &[&Detail], rect: Rect, marks: &mut Vec<Mark>) {
    let mut top = rect.y0;
    for (n, d) in ds.iter().enumerate() {
        let want = height(c, d, rect.width(), f32::INFINITY, false);
        let bottom = if n + 1 == ds.len() { rect.y1 } else { (top + want).min(rect.y1) };
        let sub = Rect::new(rect.x0, top, rect.x1, bottom);
        let _ = c.cx;
        draw_one(c, d, sub, marks);
        top = bottom;
    }
}
