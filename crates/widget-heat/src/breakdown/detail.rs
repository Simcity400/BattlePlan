use scene_marks::{Corners, Key, Point, Rect, Stamp};
use widget_core::{Format, TipRow, TipValue, Tone, Tooltip, Value};

use crate::breakdown::facts;
use crate::breakdown::layout::{self, BreakdownLayout, Cx, Entry, Ink, ListArea, ListRow, Mark, Size, text_mark};
use crate::breakdown::level::{Piece, Shown};
use crate::breakdown::model::{BreakdownModel, Detail, DetailCell, DetailTable, Form, Pair, col};

pub const RATIO: &str = "Ratio";

fn shown(c: &Cx<'_, '_>, d: &Detail) -> bool {
    match d {
        Detail::Table(_) => c.size >= Size::Medium || c.level.parts.is_empty(),
        Detail::Pair(_) | Detail::Note(_) => true,
    }
}

pub fn height(c: &Cx<'_, '_>, d: &Detail, width: f32, room: f32, alone: bool) -> f32 {
    if !shown(c, d) {
        return 0.0;
    }
    let st = &c.cx.styles.breakdown;
    let want = match d {
        Detail::Table(t) => st.detail_gap + st.detail_head_height + st.detail_row_height * t.rows.len().max(1) as f32,
        Detail::Note(text) => {
            let lines = c.cx.wrap(text, st.foot_font, width);
            st.detail_gap + st.detail_row_height * st.detail_note_ratio * lines.len() as f32
        }
        Detail::Pair(_) => st.detail_gap + st.detail_head_height + st.pair_height,
    };
    if alone { room } else { want.min(room * st.detail_room_ratio) }
}

fn cell_text(cell: &DetailCell, format: &Format, compact: bool) -> (String, bool) {
    let fig = |v: &Value, format: &Format| {
        let f = facts::figure(v, format, compact);
        if f.look.is_missing() { (facts::MISSING.to_owned(), true) } else { (f.drawn, false) }
    };
    match cell {
        DetailCell::Text(t) | DetailCell::Status(t, _) => {
            let f = facts::name_of(t);
            (f.drawn, f.look.is_missing())
        }
        DetailCell::Figure(v) => fig(v, &Format::Integer),
        DetailCell::Amount(v) => fig(v, format),
        DetailCell::Of(a, b) => {
            let (x, mx) = fig(a, &Format::Integer);
            let (y, my) = fig(b, &Format::Integer);
            (format!("{x} / {y}"), mx && my)
        }
        DetailCell::Efficiency(v) => match v.measured() {
            Some(f) => (widget_core::format::format_whole_percent(f.approx_f64()), false),
            None => (facts::MISSING.to_owned(), true),
        },
    }
}

pub(super) fn tooltip(model: &BreakdownModel, layout: &BreakdownLayout, target: &Piece) -> Option<Tooltip> {
    let index = *layout.index.get(target)?;
    let parent = layout.level.parent.map(|i| &model.rows.rows()[i].key);
    let Detail::Table(t) = model.spec.0.detail(parent)? else { return None };
    let row = &t.rows.get(index)?.cells;
    let title = &layout.entries[index].name;
    let mut facts = Vec::new();
    for (cell, column) in row.iter().zip(&t.columns).skip(1) {
        let (text, missing) = cell_text(cell, &model.spec.0.format, false);
        let value = match cell {
            DetailCell::Amount(value) => TipValue::of(&facts::figure(value, &model.spec.0.format, false)),
            DetailCell::Figure(value) => TipValue::of(&facts::figure(value, &Format::Integer, false)),
            _ if missing => TipValue::NotRecorded,
            DetailCell::Text(_) | DetailCell::Status(..) => TipValue::Text(text),
            _ => TipValue::Figure(text),
        };
        let mut fact = TipRow::new(&*column.head, value.unit(column.unit.as_deref()));
        if let DetailCell::Status(_, tone) = cell {
            fact = fact.tone(*tone);
        }
        facts.push(fact);
    }
    Some(Tooltip::new(title, Some(model.hour), facts, layout.anchor(target)))
}

fn column_font(c: &Cx<'_, '_>, column: usize) -> scene_style::TypeRole {
    let st = &c.cx.styles.breakdown;
    if column == 0 { st.detail_font } else { st.detail_figure_font }
}

fn cell_ink(c: &Cx<'_, '_>, cell: &DetailCell, column: usize, missing: bool) -> scene_marks::Color {
    let cx = c.cx;
    let ink = Ink::of(cx);
    let st = &cx.styles.breakdown;
    if missing {
        return ink.tertiary;
    }
    match cell {
        DetailCell::Status(_, Tone::Positive) => cx.ink(st.good_ink),
        DetailCell::Status(_, Tone::Accent) => cx.ink(scene_style::ColourRole::AccentInk),
        DetailCell::Status(_, Tone::Muted) => ink.tertiary,
        DetailCell::Amount(_) => ink.primary,
        _ if column == 0 => ink.primary,
        _ => ink.secondary,
    }
}

struct Column {
    x: f32,
    width: f32,
    bar: f32,
}

fn measure(c: &Cx<'_, '_>, table: &DetailTable, texts: &[Vec<(String, bool)>], rect: Rect) -> Vec<Column> {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let mut widths: Vec<_> = table.columns.iter().map(|col| cx.text.width(&col.head, &cx.ty(st.detail_head_font))).collect();
    widths[0] = widths[0].max(cx.text.width(&table.title, &cx.ty(st.detail_head_font))).max(st.detail_name_min);
    for row in texts {
        for (i, (text, _)) in row.iter().take(widths.len()).enumerate() {
            widths[i] = widths[i].max(cx.text.width(text, &cx.ty(column_font(c, i))).ceil());
        }
    }
    // Keep the subject and its main reading together. Optional columns drop
    // from the trailing edge before the subject loses its minimum width.
    let mut need = st.detail_name_min;
    let mut count = 1;
    for width in &widths[1..] {
        need += st.value_gap + width;
        if need > rect.width() {
            break;
        }
        count += 1;
    }
    widths.truncate(count);
    let gap_count = count.saturating_sub(1) as f32;
    let available = rect.width() - st.value_gap * gap_count;
    let room = (available - widths.iter().sum::<f32>()).max(0.0);
    let plot = table.rows.iter().find_map(|row| row.cells.iter().position(|cell| matches!(cell, DetailCell::Amount(_) | DetailCell::Efficiency(_))));
    let bar_width = if plot.is_some_and(|i| i < count) && room >= st.efficiency_width + st.art_gap {
        (room * 0.5).max(st.efficiency_width + st.art_gap)
    } else {
        0.0
    };
    let extra = room - bar_width;
    let pad = (extra / count as f32).floor();
    widths[0] = (available - widths[1..].iter().sum::<f32>()).min(widths[0]).max(0.0) + extra - pad * gap_count;
    let mut x = rect.x0;
    widths.into_iter().enumerate().map(|(i, width)| {
        let bar = if Some(i) == plot { bar_width } else { 0.0 };
        let col = Column { x, width, bar };
        x += width + bar + st.value_gap + pad;
        col
    }).collect()
}

fn table(c: &Cx<'_, '_>, t: &DetailTable, rect: Rect, marks: &mut Vec<Mark>, leaf: Option<&mut BreakdownLayout>) {
    if t.columns.is_empty() || rect.height() <= 0.0 {
        return;
    }
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let k = |s: &'static str| Key::of(("breakdown", "detail", &t.title, s));
    let top = rect.y0 + if leaf.is_none() { st.detail_gap } else { 0.0 };
    let head_h = if leaf.is_some() { st.detail_row_height } else { st.detail_head_height };
    let row_h = st.detail_row_height;
    if top + head_h > rect.y1 + st.fit_slack {
        return;
    }
    let texts: Vec<Vec<_>> = t.rows.iter().map(|row| row.cells.iter().zip(&t.columns).map(|(cell, col)| {
        let (mut text, missing) = cell_text(cell, &c.model.spec.0.format, c.compact());
        if !missing && let Some(unit) = &col.unit {
            text.push(' ');
            text.push_str(unit);
        }
        (text, missing)
    }).collect()).collect();
    let max = t.rows.iter().flat_map(|row| &row.cells).filter_map(|cell| match cell {
        DetailCell::Amount(v) => v.measured().map(widget_core::Fixed::approx_f64),
        _ => None,
    }).fold(0.0, f64::max);
    let columns = measure(c, t, &texts, rect);
    for (i, column) in columns.iter().enumerate() {
        let label = if i == 0 { &t.title } else { &t.columns[i].head };
        let head = cx.fit_label(label, st.detail_head_font, column.width);
        marks.push(text_mark(Key::of(("breakdown", "detail", "head")).child(i), column.x, top, head_h, head, ink.tertiary));
    }
    let mut y = top + head_h;
    let rule = |key, at, colour| Mark::Line { key, from: Point::new(rect.x0, at), to: Point::new(rect.x1, at), width: cx.hairline(), colour };
    marks.push(rule(k("rule"), y, cx.ink(st.rule)));
    let mut scrolling = leaf.map(|layout| {
        let rect = rect.with_y(y.min(rect.y1), rect.y1);
        let extent = texts.len() as f32 * row_h;
        let track = widget_core::list::pitch(row_h, extent, rect.height());
        let scroll = track.clamp(c.state.list.scroll.at());
        let list = layout.list.insert(ListArea { rect, extent, scroll, whole: track.window(scroll), rows: Vec::new(), cut: Vec::new() });
        y = 0.0;
        (&mut layout.entries, list)
    });
    for (r, (row, data)) in texts.iter().zip(&t.rows).enumerate() {
        let row_key = k("row").child(&data.key);
        let start = marks.len();
        let offset = r as f32 * row_h;
        let bounds = rect.with_y(y, y + row_h);
        if let Some((entries, list)) = &mut scrolling {
            let piece = Piece::Row(widget_core::RowKey::new(format!("~detail:{}", data.key.as_str())));
            let name = row.first().map(|v| v.0.clone()).unwrap_or_default();
            entries.push(Entry { piece: piece.clone(), name, span: (offset, row_h) });
            if offset + row_h < list.scroll || offset > list.scroll + list.whole {
                continue;
            }
            marks.push(Mark::Area { piece: piece.clone(), rect: bounds });
            if c.hover() == Some(&piece) {
                marks.push(Mark::Band { key: row_key.child("hover"), rect: bounds, colour: cx.ink(st.hover_band), radius: st.swatch_radius });
            }
        } else if y + row_h > rect.y1 + st.fit_slack {
            break;
        }
        let mut cut = columns.len() < row.len();
        for (i, (((text, missing), cell), column)) in row.iter().zip(&data.cells).zip(&columns).enumerate() {
            let colour = cell_ink(c, cell, i, *missing);
            let shaped = cx.fit_label(text, column_font(c, i), column.width);
            cut |= shaped.truncated || matches!(cell, DetailCell::Amount(v) if facts::figure(v, &c.model.spec.0.format, false).unabbreviated != *text);
            let fraction = match cell {
                DetailCell::Amount(v) if max > 0.0 => v.measured().map(|v| v.approx_f64() / max),
                DetailCell::Efficiency(v) => v.measured().map(widget_core::Fixed::approx_f64),
                _ => None,
            };
            let x = column.x + column.width + st.art_gap;
            if let Some(fraction) = fraction && column.bar > 0.0 {
                let height = st.efficiency_height;
                let top = (y + (row_h - height) * 0.5).round();
                let bar = Rect::from_size(x, top, column.bar - st.art_gap, height);
                let value = bar.with_x(x, x + bar.width() * (fraction as f32).clamp(0.0, 1.0));
                marks.push(Mark::Fill { key: row_key.child(("track", i)), rect: bar, colour: cx.ink(st.track_ground), radius: height, corners: Corners::ROUND });
                marks.push(Mark::Fill { key: row_key.child(("amount", i)), rect: value, colour: cx.ink(st.right_mark), radius: height, corners: Corners::ROUND });
            }
            marks.push(text_mark(row_key.child(("cell", i)), column.x, y, row_h, shaped, colour));
        }
        if let Some((entries, list)) = &mut scrolling {
            let entry = &entries[r];
            if cut {
                list.cut.push(entry.piece.clone());
            }
            let value = row.iter().zip(&t.columns).skip(1)
                .filter(|((s, _), _)| !s.is_empty())
                .map(|((s, _), col)| format!("{} {s}", col.head))
                .collect::<Vec<_>>().join(", ");
            marks.push(Mark::Said { key: row_key.child("detail row"), rect: bounds, name: entry.name.clone(), value, amount: String::new() });
            marks.push(rule(row_key.child("divider"), row_h, cx.ink(cx.styles.table.divider)));
            list.rows.push(ListRow {
                piece: entry.piece.clone(), top: offset, height: row_h, marks: marks.split_off(start), stamp: Stamp::fresh(),
                slot: row_key.child("slot"), group: row_key.child("group"), place: u32::try_from(r).unwrap_or(u32::MAX),
            });
        } else {
            y += row_h;
        }
    }
}

fn note(c: &Cx<'_, '_>, text: &str, rect: Rect, marks: &mut Vec<Mark>) {
    let st = &c.cx.styles.breakdown;
    let line = st.detail_row_height * st.detail_note_ratio;
    let lines = c.cx.wrap(text, st.foot_font, rect.width());
    let key = Key::of(("breakdown", "notice", text));
    let height = line * lines.len() as f32;
    let top = (rect.centre().y - height * 0.5).max(rect.y0);
    for (i, label) in lines.into_iter().enumerate() {
        let y = top + i as f32 * line;
        if y + line > rect.y1 + st.fit_slack {
            break;
        }
        marks.push(text_mark(key.child(i), rect.centre().x - label.width * 0.5, y, line, label, Ink::of(c.cx).secondary));
    }
    marks.push(Mark::Said { key, rect, name: text.into(), value: String::new(), amount: String::new() });
}

// At the end of a drill all three views use the same detail surface. A single
// terminal amount names the result directly instead of drawing a 100% chart.
pub(super) fn standalone(c: &Cx<'_, '_>, body: Rect) -> Option<BreakdownLayout> {
    if !c.level.hidden.is_empty() || layout::says_nothing(c.model) {
        return None;
    }
    let one = match c.level.parts.as_slice() {
        [] => None,
        [part] if part.row.is_some() && !part.drills && part.amount.is_some() && !super::mosaic::hidden(c.model, part) => Some(part),
        _ => return None,
    };
    let details = layout::details_of(c);
    let mut l = layout::empty_layout(c, body);
    let mut marks = Vec::new();
    let mut rect = layout::split_outside(c, body, &mut marks);
    let st = &c.cx.styles.breakdown;
    let width = rect.width().min(st.list_max_width);
    let x = rect.centre().x - width * 0.5;
    rect = rect.with_x(x, x + width);
    match details.as_slice() {
        [Detail::Table(t)] => {
            if let Some(part) = one {
                let h = st.detail_row_height + st.detail_gap;
                if rect.height() >= h + st.detail_row_height * 2.0 {
                    let title = c.cx.fit_label(&part.full, st.open_name_font, rect.width());
                    marks.push(text_mark(Key::of("sole design"), x, rect.y0, h, title, Ink::of(c.cx).primary));
                    rect.y0 += h;
                }
            }
            table(c, t, rect, &mut marks, Some(&mut l));
        }
        [Detail::Pair(p)] if one.is_none() => pair(c, p, rect, &mut marks),
        [Detail::Note(text)] if one.is_none() => note(c, text, rect, &mut marks),
        [] => single(c, one?, rect, &mut marks, &mut l),
        _ => return None,
    }
    layout::shown_marks(c, &mut marks);
    l.picture = marks;
    Some(l)
}

fn single(c: &Cx<'_, '_>, part: &Shown, rect: Rect, marks: &mut Vec<Mark>, l: &mut BreakdownLayout) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let k = |s: &'static str| layout::key(s, &part.piece);
    let amount = c.amount_text(part).drawn;
    let value = match c.model.spec.0.unit.as_deref() {
        Some(unit) => format!("{amount} {unit}"),
        None => amount,
    };
    let figure = [scene_style::TypeRole::FigureHero, st.hole_figure_font].into_iter()
        .filter(|&font| cx.ty(font).line_height + st.detail_row_height <= rect.height())
        .find_map(|font| cx.fit_entire(&value, font, rect.width()))
        .unwrap_or_else(|| cx.fit_label(&value, st.value_font, rect.width()));
    let mut name = part.full.clone();
    if c.form == Form::Parts && c.state.path.is_empty() && let Some(&i) = c.level.skipped.first() {
        let context = super::level::plain_name(&c.model.rows, i);
        if !context.is_empty() && context != "All" && context != name {
            name = format!("{context} \u{b7} {name}");
        }
    }
    let caption_text = cx.fit_label(&name, st.open_name_font, rect.width());
    let quantities = super::family::quantities(c.model, part);
    let units = quantities.first().and_then(|row| {
        let text = facts::quantity_caption(row.figure()?, &row.label, quantities.get(1).and_then(TipRow::figure));
        cx.fit_entire(&text, st.hole_name_font, rect.width())
    });
    let line = st.detail_row_height;
    let h = (figure.ascent + figure.descent + st.art_gap).max(line);
    let units = units.filter(|_| rect.height() >= line * 2.0 + h);
    let height = line + h + if units.is_some() { line } else { 0.0 };
    let mid = rect.centre();
    let top = (mid.y - height * 0.5).max(rect.y0);
    let caption = Rect::from_size(mid.x - caption_text.width * 0.5, top, caption_text.width, line);
    if let Some((art, w, h)) = layout::row_art(c, part) && top >= rect.y0 + h + st.art_gap {
        let size = ((top - rect.y0 - st.art_gap) / h).min(2.0);
        let image = Rect::from_size(mid.x - w * size * 0.5, top - h * size - st.art_gap, w * size, h * size);
        marks.push(Mark::Art { key: k("summary art"), rect: image, art, radius: widget_core::art::flag_radius(cx) });
    }
    marks.push(text_mark(k("summary label"), caption.x0, top, line, caption_text, ink.primary));
    marks.push(text_mark(k("summary value"), mid.x - figure.width * 0.5, top + line, h, figure, cx.ink(scene_style::ColourRole::AccentInk)));
    if let Some(units) = units {
        marks.push(text_mark(k("summary units"), mid.x - units.width * 0.5, top + line + h, line, units, ink.secondary));
    }
    let bounds = rect.with_y(top, (top + height).min(rect.y1));
    let piece = part.piece.clone();
    marks.push(Mark::Said { key: k("summary"), rect: bounds, name, value, amount: c.amount_text(part).drawn });
    marks.push(Mark::Area { piece: piece.clone(), rect: bounds });
    if c.form != Form::Parts {
        super::ring_labels::toggle(part, caption, 0.0, marks);
    }
    l.entries.push(Entry { piece: piece.clone(), name: part.full.clone(), span: (0.0, bounds.height()) });
    l.anchors.insert(piece, bounds);
}

fn pair(c: &Cx<'_, '_>, p: &Pair, rect: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let k = |s: &'static str| Key::of(("breakdown", "pair", s));
    let taken = p.taken.measured().map(widget_core::Fixed::approx_f64);
    let dealt = p.dealt.measured().map(widget_core::Fixed::approx_f64);
    let ratio = facts::ratio(&p.dealt, &p.taken, None);
    let ratio_ink = match (dealt, taken) {
        (Some(d), Some(t)) if t > 0.0 && d > t => cx.ink(st.good_ink),
        (Some(d), Some(t)) if d < t => cx.ink(st.bad_ink),
        _ => ink.secondary,
    };
    let value = |v: &Value| {
        let f = facts::figure(v, &c.model.spec.0.format, c.compact());
        if f.look.is_missing() { facts::MISSING.to_owned() } else { f.drawn }
    };
    let data = [
        (p.left.as_ref(), value(&p.taken), cx.ink(st.bad_ink)),
        (RATIO, ratio.unwrap_or_else(|| facts::MISSING.to_owned()), ratio_ink),
        (p.right.as_ref(), value(&p.dealt), cx.ink(scene_style::ColourRole::AccentInk)),
    ];
    let width = rect.width() / data.len() as f32;
    let font = [scene_style::TypeRole::FigureHero, st.hole_figure_font, scene_style::TypeRole::FigureStrong, st.value_font].into_iter()
        .filter(|&font| cx.ty(font).line_height + st.detail_head_height + st.pair_bar_height <= rect.height())
        .find(|&font| data.iter().all(|(_, text, _)| cx.text.width(text, &cx.ty(font)) + st.art_gap <= width))
        .unwrap_or(st.share_font);
    let step = cx.ty(font).line_height.max(st.detail_row_height);
    let line = st.detail_head_height;
    let gap = st.detail_gap.min((rect.height() - line - step - st.pair_bar_height).max(0.0));
    let bar_h = st.pair_bar_height.min((rect.height() - step - line - gap).max(0.0));
    let top = (rect.centre().y - (step + line + gap + bar_h) * 0.5).max(rect.y0);
    if let Some(i) = c.level.parent && top - rect.y0 >= st.flag_h * 2.0 + gap {
        let name = super::level::plain_name(&c.model.rows, i);
        let art = c.model.rows.column(col::ART).and_then(|column| c.model.rows.cell(i, column).art());
        let flag = art.filter(|a| a.is_flag() && a.why_missing().is_none());
        let w = if flag.is_some() { st.flag_w * 2.0 + st.art_gap } else { 0.0 };
        let label = cx.fit_label(&name, st.open_name_font, (rect.width() - w).max(0.0));
        let left = rect.centre().x - (w + label.width) * 0.5;
        let y = top - gap - st.flag_h * 2.0;
        if let Some(flag) = flag {
            let rect = Rect::from_size(left, y, st.flag_w * 2.0, st.flag_h * 2.0);
            marks.push(Mark::Art { key: k("opponent"), rect, art: flag.clone(), radius: widget_core::art::flag_radius(cx) });
        }
        marks.push(text_mark(k("name"), left + w, y, st.flag_h * 2.0, label, ink.primary));
    }
    for (i, (label, text, colour)) in data.into_iter().enumerate() {
        let x = rect.x0 + width * i as f32;
        let mid = x + width * 0.5;
        let head = cx.fit_label(label, st.detail_head_font, width);
        let figure = cx.fit_label(&text, font, width);
        marks.push(text_mark(k("label").child(i), mid - head.width * 0.5, top, line, head, ink.secondary));
        marks.push(text_mark(k("value").child(i), mid - figure.width * 0.5, top + line, step, figure, colour));
        marks.push(Mark::Said { key: k("metric").child(i), rect: Rect::from_size(x, top, width, step + line), name: label.into(), value: text.clone(), amount: text });
    }
    if let (Some(t), Some(d)) = (taken, dealt) && t + d > 0.0 && bar_h > 0.0 {
        let y = top + line + step + gap;
        let split = rect.x0 + rect.width() * (t / (t + d)) as f32;
        let bar = rect.with_y(y, y + bar_h);
        marks.push(Mark::Fill { key: k("left"), rect: bar.with_x(rect.x0, split), colour: cx.ink(st.left_mark), radius: st.swatch_radius, corners: Corners::ROUND_LEFT });
        marks.push(Mark::Fill { key: k("right"), rect: bar.with_x(split, rect.x1), colour: cx.ink(st.right_mark), radius: st.swatch_radius, corners: Corners::ROUND_RIGHT });
    }
}

fn draw_one(c: &Cx<'_, '_>, d: &Detail, rect: Rect, marks: &mut Vec<Mark>) {
    if !shown(c, d) || rect.height() <= 0.0 {
        return;
    }
    match d {
        Detail::Table(t) => table(c, t, rect, marks, None),
        Detail::Pair(p) => pair(c, p, rect, marks),
        Detail::Note(text) => note(c, text, rect, marks),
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
        draw_one(c, d, sub, marks);
        top = bottom;
    }
}
