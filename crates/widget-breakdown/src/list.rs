use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, Stamp, Tween};
use widget_core::fit::{Priority, Slot, allocate, sample_widest_with, use_alt_for_group_with};
use widget_core::stamp::{row_stamp, unchanged};
use widget_core::value::Text;
use widget_core::{Look, Shown, TextValue, Value};

use crate::facts::{self, Split};
use crate::layout::{BreakdownLayout, Ctx2, Entry, Ink, ListArea, ListRow, Mark, Piece, Prior, Spoken, inner_rect, item_spoken, missing_marks, positive, printed, qualified, rest_spoken, row_colour, shown, shown_as, tab, text_mark, total_line, whole_spoken};
use crate::model::{BreakdownModel, Form};
use widget_core::model::RowKey;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub piece: Piece,
    pub row: Option<usize>,
    pub depth: u8,
    pub height: f32,
    pub open: Option<bool>,
    pub last: bool,
}

pub fn label(text: &str) -> Option<TextValue> {
    Text::new(text).ok().map(TextValue::Known)
}

pub fn name_at(c: &Ctx2<'_, '_>, line: &Line) -> Option<TextValue> {
    match line.row {
        Some(i) => c.model.rows.cell(i, c.cols.name).text().cloned(),
        None => label(facts::REST),
    }
}

pub fn group_key(piece: &Piece) -> (Key, Key) {
    let id = match piece {
        Piece::Row(k) => Key::of(("breakdown", "row", k.as_str())),
        other => Key::of(("breakdown", "piece", format!("{other:?}").as_str())),
    };
    (id.child("group"), id.child("slot"))
}


fn descendants(t: &widget_core::Table, parent: usize, at: usize) -> usize {
    let mut held: Vec<&RowKey> = vec![&t.rows()[at].key];
    let mut k = at + 1;
    while k < t.len() {
        match t.cell(k, parent).key() {
            Some(p) if held.contains(&p) => held.push(&t.rows()[k].key),
            _ => break,
        }
        k += 1;
    }
    k - at - 1
}

pub fn steady(c: &Ctx2<'_, '_>, pm: &BreakdownModel, i: usize) -> bool {
    let mut top = i;
    while let Some(p) = c.tree.parent[top] {
        top = p;
    }
    let t = &c.model.rows;
    let Some(j) = pm.rows.position(&t.rows()[top].key) else { return false };
    let n = descendants(t, c.cols.parent, top);
    n == descendants(&pm.rows, c.cols.parent, j) && (0..=n).all(|m| unchanged(Some((t, top + m)), Some((&pm.rows, j + m)), None))
}

#[expect(clippy::too_many_arguments, reason = "list area carries its column geometry for cache validation alongside row placement")]
pub fn area(c: &Ctx2<'_, '_>, rect: Rect, lines: &[Line], tab_reserve: (bool, bool), columns: (f32, f32, f32, f32), use_tags: bool, prior: Option<&mut Prior<'_>>, steady_too: impl Fn(&BreakdownModel) -> bool, mut place: impl FnMut(&Line) -> (Vec<Mark>, Spoken)) -> (ListArea, Vec<Entry>) {
    let mut tops = Vec::with_capacity(lines.len());
    let mut y = 0.0;
    for l in lines {
        tops.push((y, l.height));
        y += l.height;
    }
    let extent = y;
    let viewport = rect.height().max(0.0);
    let scroll = c.state.list.scroll.clamp(0.0, (extent - viewport).max(0.0));
    let (pm, mut old, settled) = match prior {
        Some(p) if p.same => {
            let same_tabs = p.layout.list.as_ref().is_some_and(|l| l.tab_reserve == tab_reserve && l.columns == columns && l.use_tags == use_tags);
            (Some(p.model), p.layout.list.as_mut().map(|l| std::mem::take(&mut l.rows)).unwrap_or_default(), p.layout.composition == c.composition() && same_tabs)
        }
        _ => (None, Vec::new(), false),
    };
    let context = settled && pm.is_some_and(&steady_too);
    let first = tops.partition_point(|(top, h)| top + h <= scroll);
    let mut rows = Vec::new();
    let mut i = first;
    while i < lines.len() && tops[i].0 < scroll + viewport {
        let line = &lines[i];
        let before = old.iter().position(|r| r.piece == line.piece).map(|j| old.swap_remove(j));
        let (group, slot) = group_key(&line.piece);
        let row = match (pm, before) {
            (Some(pm), Some(mut b)) if context && b.line == *line && line.row.is_some_and(|r| steady(c, pm, r)) => {
                let (now, then) = (line.row.expect("a placed row"), b.row.expect("a placed row"));
                if unchanged(Some((&c.model.rows, now)), Some((&pm.rows, then)), None) {
                    b.stamp = row_stamp((&c.model.rows, now), Some(((&pm.rows, then), b.stamp)), None, true);
                    b.top = tops[i].0;
                    b.row = Some(now);
                    b
                } else {
                    let (marks, spoken) = place(line);
                    ListRow { piece: line.piece.clone(), line: line.clone(), row: line.row, top: tops[i].0, height: line.height, marks, spoken, stamp: Stamp::fresh(), group, slot }
                }
            }
            (pm, before) => {
                let (marks, spoken) = place(line);
                let mut row = ListRow { piece: line.piece.clone(), line: line.clone(), row: line.row, top: tops[i].0, height: line.height, marks, spoken, stamp: Stamp::fresh(), group, slot };
                if let (Some(pm), Some(b)) = (pm, before) {
                    let drawn_same = b.marks == row.marks && b.spoken == row.spoken && b.height == row.height;
                    row.stamp = match (line.row, b.row) {
                        (Some(now), Some(then)) => row_stamp((&c.model.rows, now), Some(((&pm.rows, then), b.stamp)), None, drawn_same),
                        (None, None) if drawn_same => b.stamp,
                        _ => Stamp::fresh(),
                    };
                }
                row
            }
        };
        rows.push(row);
        i += 1;
    }
    let entries = lines.iter().zip(&tops).map(|(l, span)| Entry { piece: l.piece.clone(), name: name_at(c, l), span: *span, node: None }).collect();
    let pieces = lines.iter().map(|l| l.piece.clone()).collect();
    (ListArea { rect, extent, scroll, tops, pieces, rows, tab_reserve, columns, use_tags }, entries)
}

pub fn in_view(lines: &[Line], viewport: f32, scroll: f32) -> Vec<Line> {
    let extent: f32 = lines.iter().map(|l| l.height).sum();
    let scroll = scroll.clamp(0.0, (extent - viewport.max(0.0)).max(0.0));
    let mut y = 0.0;
    lines
        .iter()
        .filter(|l| {
            let top = y;
            y += l.height;
            top + l.height > scroll && top < scroll + viewport
        })
        .cloned()
        .collect()
}

pub fn rows_below(c: &Ctx2<'_, '_>, i: usize) -> usize {
    let kids = c.kids(i);
    kids.iter().map(|&k| 1 + c.tree.kids[k].len()).sum()
}

pub fn bands(c: &Ctx2<'_, '_>, piece: &Piece, band: Rect, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let s = &c.state.list;
    let (group, _) = group_key(piece);
    marks.push(Mark::Area { piece: piece.clone(), rect: Tween::from(band) });
    marks.push(Mark::Own(Some(piece.clone())));
    let pinned = s.pinned.as_ref() == Some(piece);
    let focused = s.keyboard && s.focus.as_ref() == Some(piece);
    if !pinned && s.hover.as_ref() == Some(piece) {
        marks.push(Mark::Band { key: group.child("band"), rect: band, colour: cx.ink(st.hover_band) });
    }
    if pinned || focused {
        marks.push(Mark::Focus { key: group.child("focus"), rect: band });
    }
}

pub struct Columns {
    pub band_x0: f32,
    pub band_x1: f32,
    pub name_x: f32,
    pub name_w: f32,
    pub bar_x: f32,
    pub bar_w: f32,
    pub value_x: f32,
    pub value_w: f32,
    pub share_x: f32,
    pub share_w: f32,
    pub val_tab: bool,
    pub share_tab: bool,
    pub use_tags: bool,
}

pub fn expanded(c: &Ctx2<'_, '_>, visible_rows: usize, narrow: bool) -> Vec<bool> {
    let n = c.model.rows.len();
    let mut open = vec![false; n];
    if narrow {
        return open;
    }
    let st = &c.cx.styles.breakdown;
    let budget_min = st.expand_min_count as usize;
    let mut budget = visible_rows.checked_sub(c.tree.parts.len()).unwrap_or(0);
    if budget >= budget_min {
        for &p in &c.tree.parts {
            let below = rows_below(c, p);
            if below == 0 {
                continue;
            }
            if budget < budget_min {
                break;
            }
            open[p] = true;
            budget = budget.saturating_sub(below);
        }
    }
    for &p in &c.tree.parts {
        if let Some(on) = c.state.toggle(&c.model.rows.rows()[p].key) {
            open[p] = on && rows_below(c, p) > 0;
        }
    }
    open
}

#[expect(clippy::too_many_arguments, reason = "a row figure takes its geometry, font role, ink and partial-tab reservation")]
fn value_text(c: &Ctx2<'_, '_>, v: &Value, right: f32, top: f32, height: f32, key: Key, font: scene_style::TypeRole, ink: Color, reserve_tab: bool, marks: &mut Vec<Mark>) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let f = printed(v, &c.model.spec.0.format);
    let reserve = if reserve_tab { st.partial_gap + cx.styles.table.partial_tab_w } else { 0.0 };
    let t = cx.shape(&f.drawn, font, None);
    let x = right - reserve - t.width;
    marks.push(text_mark(key, x, top, height, t, ink));
    if qualified(f.look) {
        let (m, _) = tab(key.child("tab"), right - cx.styles.table.partial_tab_w, f32::midpoint(top, top + height), cx);
        marks.push(m);
    }
}

#[expect(clippy::too_many_arguments, reason = "a row share takes its geometry and partial-tab reservation")]
fn share_text(c: &Ctx2<'_, '_>, share: &widget_core::Share, right: f32, top: f32, height: f32, key: Key, reserve_tab: bool, marks: &mut Vec<Mark>) -> Look {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let f = share.text();
    if f.look.is_missing() {
        return f.look;
    }
    let reserve = if reserve_tab { st.partial_gap + cx.styles.table.partial_tab_w } else { 0.0 };
    let t = cx.shape(&f.drawn, st.share_font, None);
    marks.push(text_mark(key, right - reserve - t.width, top, height, t, Ink::of(cx).secondary));
    if qualified(f.look) {
        let (m, _) = tab(key.child("tab"), right - cx.styles.table.partial_tab_w, f32::midpoint(top, top + height), cx);
        marks.push(m);
    }
    f.look
}

pub fn share_shown(c: &Ctx2<'_, '_>, it: &facts::Item<'_>, drawn: Option<Look>, marks: &mut Vec<Mark>) {
    let subject = c.subject(it.row);
    if it.value.value().measured().is_none() {
        return;
    }
    match (&it.share, drawn) {
        (_, Some(look)) => shown(marks, &subject, "share", look),
        (Some(s), None) if s.text().look.is_missing() => shown(marks, &subject, "share", s.text().look),
        (None, _) if c.whole.withheld.is_some() => shown_as(marks, &subject, "share", Shown::Withheld),
        _ => {}
    }
}

pub fn layout(c: &Ctx2<'_, '_>, body: Rect, prior: Option<&mut Prior<'_>>) -> BreakdownLayout {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let t = &c.model.rows;
    let narrow = body.width() < st.narrow_below;
    let inner = inner_rect(body, narrow, cx);
    let mut picture = Vec::new();
    let total = total_line(c, Rect::new(inner.x0, inner.y0, inner.x1, inner.y0 + st.total_line_height), narrow, &mut picture);
    let top = total.rect.y1 + st.total_gap;
    let inset = st.legend_band_inset;
    let rect = Rect::new((inner.x0 - inset).max(body.x0), top.min(inner.y1), (inner.x1 + inset).min(body.x1), inner.y1);
    let visible_rows = ((rect.height() / st.parts_row_height).floor() as usize).max(1);
    let open = expanded(c, visible_rows, narrow);
    let max = scale_of(&c.tree.parts, |p| c.value(p).into_owned(), c.whole.rest.as_ref());
    let next_max = c.next.filter(|n| n.spec.0.form == Form::Parts).map(parts_max);

    let mut lines = Vec::with_capacity(t.len() + 1);
    let mut expandable = Vec::new();
    let mut opened = Vec::new();
    let mut unlisted = Vec::new();
    for &p in &c.tree.parts {
        let has = !narrow && rows_below(c, p) > 0;
        if has {
            expandable.push(t.rows()[p].key.clone());
        }
        if open[p] {
            opened.push(t.rows()[p].key.clone());
        }
        let at = lines.len() + 1;
        let kids = segmented(c, &c.item(p), has.then_some(open[p])).unwrap_or_default();
        unlisted.extend(kids.into_iter().filter(|&kid| positive(&c.value(kid)).is_some()).map(|kid| (Piece::Row(t.rows()[kid].key.clone()), at)));
        lines.push(Line { piece: Piece::Row(t.rows()[p].key.clone()), row: Some(p), depth: 0, height: st.parts_row_height, open: has.then_some(open[p]), last: false });
        if open[p] {
            let kids = c.kids(p);
            let n = kids.len();
            for (k, &kid) in kids.iter().enumerate() {
                let grand = &c.tree.kids[kid];
                lines.push(Line { piece: Piece::Row(t.rows()[kid].key.clone()), row: Some(kid), depth: 1, height: st.parts_child_height, open: None, last: k + 1 == n && grand.is_empty() });
                for (g, &item) in grand.iter().enumerate() {
                    lines.push(Line { piece: Piece::Row(t.rows()[item].key.clone()), row: Some(item), depth: 1 + 1, height: st.parts_item_height, open: None, last: k + 1 == n && g + 1 == grand.len() });
                }
            }
        }
    }
    if c.whole.rest.is_some() {
        lines.push(Line { piece: Piece::Rest, row: None, depth: 0, height: st.parts_row_height, open: None, last: false });
    }
    let val_tab = lines.iter().any(|l| match l.row {
        Some(i) => qualified(c.look(&c.value(i))),
        None => c.whole.rest.as_ref().is_some_and(|r| qualified(c.look(r))),
    });
    let share_tab = qualified(c.whole_look()) && c.whole.withheld.is_none() && c.whole.unsplit.is_none();

    let sample = cx.styles.frame.label_sample_count as usize;
    let tab_w = st.partial_gap + cx.styles.table.partial_tab_w;
    let name_style = cx.ty(st.name_font);
    let item_style = cx.ty(st.item_font);
    let val_style = cx.ty(st.value_font);
    let share_style = cx.ty(st.share_font);
    let name_desired = sample_widest_with(
        &lines,
        sample,
        |line| match line.row {
            Some(i) => t.cell(i, c.cols.name).text().and_then(TextValue::text).map_or(1, |s| s.as_str().len()) + usize::from(line.depth),
            None => facts::REST.len(),
        },
        |line| {
            let Some(i) = line.row else {
                return st.parts_swatch + st.parts_swatch_gap + cx.text.width(facts::REST, &name_style);
            };
            let indent = match line.depth {
                0 => 0.0,
                1 => st.parts_child_indent,
                _ => st.parts_item_indent,
            };
            let has_art = facts::art_of(t, &c.cols, i).is_some() && !narrow && line.depth < 1 + 1;
            let lead = if has_art {
                st.flag_w + st.flag_gap
            } else if line.depth == 0 {
                st.parts_swatch + st.parts_swatch_gap
            } else {
                0.0
            };
            let font = if line.depth > 1 { &item_style } else { &name_style };
            let drawn = t.cell(i, c.cols.name).text().map(|tv| facts::name_of(tv).drawn).unwrap_or_default();
            indent + lead + cx.text.width(&drawn, font)
        },
    );
    let value_desired = sample_widest_with(
        &lines,
        sample,
        |line| match line.row {
            Some(i) => c.value(i).measured().map_or(1, |f| f.approx_f64().abs() as usize),
            None => c.whole.rest.as_ref().and_then(Value::measured).map_or(1, |f| f.approx_f64().abs() as usize),
        },
        |line| {
            let v = match line.row {
                Some(i) => c.value(i).into_owned(),
                None => c.whole.rest.clone().unwrap_or(Value::Zero),
            };
            let f = printed(&v, &c.model.spec.0.format);
            if f.look.is_missing() {
                0.0
            } else {
                cx.text.width(&f.drawn, &val_style) + if val_tab { tab_w } else { 0.0 }
            }
        },
    );
    let share_desired = if narrow {
        0.0
    } else {
        sample_widest_with(
            &lines,
            sample,
            |line| usize::from(line.row.is_some()),
            |line| {
                let Some(i) = line.row else { return 0.0 };
                let it = c.item(i);
                let Some(s) = &it.share else { return 0.0 };
                let f = s.text();
                if f.look.is_missing() {
                    0.0
                } else {
                    cx.text.width(&f.drawn, &share_style) + if share_tab { tab_w } else { 0.0 }
                }
            },
        )
    };

    let w = inner.width();
    let gap = if narrow { st.parts_gap_narrow } else { st.parts_gap };
    let gaps = if narrow { gap + gap } else { gap + gap + gap };
    let avail = (w - gaps).max(0.0);
    let name_max = if narrow {
        st.parts_name_narrow_max.max((w * st.parts_name_narrow_ratio).floor()).min(st.parts_name_max)
    } else {
        st.parts_name_max.min((w * st.parts_name_max_ratio).floor()).max(st.parts_name_min)
    };
    let name_min = st.parts_name_min.min(name_max);
    let value_max = if narrow { st.parts_value_narrow } else { st.parts_value_width };
    let value_min = st.parts_value_min.min(value_max);
    let share_max = if narrow { 0.0 } else { st.parts_share_width };
    let share_min = if narrow { 0.0 } else { st.parts_share_min.min(share_max) };
    let slots = [
        Slot { min: name_min, desired: name_desired.ceil().max(name_min), max: name_max, priority: Priority::Primary, grow: false },
        Slot { min: st.parts_bar_min, desired: st.parts_bar_min, max: avail, priority: Priority::Secondary, grow: true },
        Slot { min: value_min, desired: value_desired.ceil().max(value_min), max: value_max, priority: Priority::Primary, grow: false },
        Slot { min: share_min, desired: share_desired.ceil().max(share_min), max: share_max, priority: Priority::Primary, grow: false },
    ];
    let mut allocated = allocate(avail, &slots).into_iter();
    let name_w = allocated.next().unwrap_or(0.0).round();
    let _bar_alloc = allocated.next().unwrap_or(0.0);
    let value_w = allocated.next().unwrap_or(0.0).round();
    let share_w = if narrow { 0.0 } else { allocated.next().unwrap_or(0.0).round() };
    let bar_w = st.parts_bar_min.max(w - name_w - value_w - share_w - gaps);
    let name_x = inner.x0;
    let bar_x = name_x + name_w + gap;
    let value_x = bar_x + bar_w + gap;
    let share_x = if narrow { value_x + value_w } else { value_x + value_w + gap };

    let in_view = in_view(&lines, rect.height(), c.state.list.scroll);
    let use_tags = use_alt_for_group_with(
        &in_view,
        sample,
        |line| {
            let Some(i) = line.row else { return 0 };
            if facts::country_of(t, &c.cols, i).is_none() {
                return 0;
            }
            t.cell(i, c.cols.name).text().and_then(TextValue::text).map_or(0, |s| s.as_str().len()) + usize::from(line.depth)
        },
        |line| {
            let i = line.row?;
            let _ = facts::country_of(t, &c.cols, i)?;
            let tv = t.cell(i, c.cols.name).text()?;
            let f = facts::name_of(tv);
            if f.look.is_missing() {
                return Some(true);
            }
            let indent = match line.depth {
                0 => 0.0,
                1 => st.parts_child_indent,
                _ => st.parts_item_indent,
            };
            let has_art = facts::art_of(t, &c.cols, i).is_some() && !narrow && line.depth < 1 + 1;
            let lead = if has_art {
                st.flag_w + st.flag_gap
            } else if line.depth == 0 {
                st.parts_swatch + st.parts_swatch_gap
            } else {
                0.0
            };
            let font = if line.depth > 1 { &item_style } else { &name_style };
            let room = (name_w - indent - lead).max(0.0);
            Some(cx.text.width(&f.drawn, font) <= room)
        },
    );

    let cols = Columns { band_x0: rect.x0, band_x1: rect.x1, name_x, name_w, bar_x, bar_w, value_x, value_w, share_x, share_w, val_tab, share_tab, use_tags };
    let (list, mut entries) = area(c, rect, &lines, (val_tab, share_tab), (name_w, bar_w, value_w, share_w), use_tags, prior, |pm| parts_max(pm) == max, |line| part_row(c, line, &cols, (max, next_max), narrow));
    entries.insert(0, Entry { piece: Piece::Whole, name: label(&c.model.spec.0.label), span: (0.0, 0.0), node: Some((total.figure, whole_spoken(c))) });
    if c.whole.unsplit.is_some() {
        let mut m = Vec::new();
        let f = printed(&Value::NotRecorded(c.whole.unsplit.clone().expect("checked")), &c.model.spec.0.format);
        missing_marks(Key::of(("breakdown", "unsplit")), Rect::new(bar_x, rect.y0, bar_x + bar_w, rect.y0 + st.parts_row_height), &f, false, cx, &mut m);
        picture.push(Mark::Own(Some(Piece::Whole)));
        picture.extend(m);
        picture.push(Mark::Own(None));
    }
    BreakdownLayout { body, form: Form::Parts, narrow, cols: c.cols.clone(), picture, picture_stamp: Stamp::fresh(), whole_rect: total.figure, list: Some(list), entries, unlisted, ring: None, open: opened, expandable, composition: Default::default(), index: Default::default() }
}

fn scale_of(parts: &[usize], value: impl Fn(usize) -> Value, rest: Option<&Value>) -> f64 {
    parts.iter().filter_map(|&p| positive(&value(p))).chain(rest.and_then(positive)).fold(0.0f64, f64::max)
}

pub fn parts_max(m: &BreakdownModel) -> f64 {
    let cols = facts::Cols::of(&m.rows);
    let tree = facts::Tree::of(&m.rows, &cols);
    let whole = facts::whole(&m.rows, &cols, &tree, &m.spec.0);
    scale_of(&tree.parts, |p| facts::cell_value(&m.rows, p, cols.value).into_owned(), whole.rest.as_ref())
}

fn segmented(c: &Ctx2<'_, '_>, it: &facts::Item<'_>, open: Option<bool>) -> Option<Vec<usize>> {
    let kids = c.kids(it.row);
    (open != Some(true) && !it.below_zero && positive(&it.value.value()).is_some() && matches!(it.split, Split::Drawn { .. }) && !kids.is_empty()).then_some(kids)
}

fn bar_fill(v: Option<f64>, max: f64, width: f32, min: f32) -> f32 {
    match v {
        Some(v) if max > 0.0 => ((v / max) as f32 * width).max(min),
        _ => 0.0,
    }
}

fn part_row(c: &Ctx2<'_, '_>, line: &Line, g: &Columns, (max, next_max): (f64, Option<f64>), narrow: bool) -> (Vec<Mark>, Spoken) {
    let cx = c.cx;
    let st = &cx.styles.breakdown;
    let ink = Ink::of(cx);
    let h = line.height;
    let mid = f32::midpoint(h, 0.0);
    let band = Rect::new(g.band_x0, 0.0, g.band_x1, h);
    let mut marks = Vec::new();
    bands(c, &line.piece, band, &mut marks);
    let (group, _) = group_key(&line.piece);
    let k = |s: &'static str| group.child(s);
    let bar_h = match line.depth {
        0 => st.parts_bar_height,
        1 => st.parts_child_bar_height,
        _ => st.parts_item_bar_height,
    };
    let radius = if line.depth == 0 { st.parts_bar_radius } else { st.parts_child_bar_radius };
    let by = (mid - f32::midpoint(bar_h, 0.0)).round();
    let track = Rect::new(g.bar_x, by, g.bar_x + g.bar_w, by + bar_h);

    let Some(i) = line.row else {
        let rest = c.whole.rest.clone().expect("a rest line has a rest");
        let sw = Rect::from_size(g.name_x, (mid - f32::midpoint(st.parts_swatch, 0.0)).round(), st.parts_swatch, st.parts_swatch);
        marks.push(Mark::Hatch { key: k("swatch"), rect: Tween::from(sw), radius: st.swatch_radius });
        let name = cx.fit_label(facts::REST, st.name_font, (g.name_w - st.parts_swatch - st.parts_swatch_gap).max(0.0));
        marks.push(text_mark(k("name"), sw.x1 + st.parts_swatch_gap, 0.0, h, name, ink.secondary));
        let fill = bar_fill(positive(&rest), max, g.bar_w, st.min_bar);
        marks.push(Mark::Fill { key: k("track"), rect: Tween::from(track), colour: cx.ink(st.track_ground), radius, corners: Corners::ROUND_RIGHT });
        if fill > 0.0 {
            marks.push(Mark::Hatch { key: k("bar"), rect: Tween::from(track.with_x(g.bar_x, g.bar_x + fill)), radius });
        }
        value_text(c, &rest, g.value_x + g.value_w, 0.0, h, k("value"), st.value_font, ink.primary, g.val_tab, &mut marks);
        shown_as(&mut marks, &Arc::from(""), "unaccounted", Shown::Missing);
        return (marks, rest_spoken(c, &rest));
    };
    let it = c.item(i);
    let subject = c.subject(i);
    let colour = row_colour(&c.model.rows, &c.cols, &c.tree, i, &st.segment_tint_ratios, cx);
    let name = facts::name_of(it.name);
    let indent = match line.depth {
        0 => 0.0,
        1 => st.parts_child_indent,
        _ => st.parts_item_indent,
    };
    let mut x = g.name_x + indent;
    if line.depth > 0 {
        let tx = g.name_x + if line.depth == 1 { st.tree_x } else { st.tree_item_x };
        let rule = cx.ink(st.tree_rule);
        let hl = cx.hairline();
        marks.push(Mark::Line { key: k("tree"), from: Point::new(tx, 0.0), to: Point::new(tx, if line.last { mid } else { h }), width: hl, colour: rule });
        marks.push(Mark::Line { key: k("arm"), from: Point::new(tx, mid), to: Point::new(tx + st.tree_arm, mid), width: hl, colour: rule });
    }
    let art = facts::art_of(&c.model.rows, &c.cols, i).filter(|_| !narrow && line.depth < 1 + 1);
    if let Some(a) = art {
        let fr = Rect::from_size(x, (mid - f32::midpoint(st.flag_h, 0.0)).round(), st.flag_w, st.flag_h);
        marks.push(Mark::Art { key: k("art"), rect: fr, art: a.clone() });
        if it.art.is_some() {
            shown_as(&mut marks, &subject, "art", Shown::Missing);
        }
        x = fr.x1 + st.flag_gap;
    } else if line.depth == 0 {
        let sw = Rect::from_size(x, (mid - f32::midpoint(st.parts_swatch, 0.0)).round(), st.parts_swatch, st.parts_swatch);
        marks.push(Mark::Fill { key: k("swatch"), rect: Tween::from(sw), colour, radius: st.swatch_radius, corners: Corners::ROUND });
        x = sw.x1 + st.parts_swatch_gap;
    }
    let font = if line.depth > 1 { st.item_font } else { st.name_font };
    let tag = (!name.look.is_missing()).then(|| facts::country_of(&c.model.rows, &c.cols, i)).flatten();
    let nt = cx.fit_group_label(&name.drawn, tag, g.use_tags, font, (g.name_x + g.name_w - x).max(0.0));
    let name_ink = if name.look.is_missing() || line.depth > 1 { ink.secondary } else { ink.primary };
    marks.push(text_mark(k("name"), x, 0.0, h, nt, name_ink));
    shown(&mut marks, &subject, "name", name.look);

    let f = it.value.text();
    if f.look.is_missing() {
        missing_marks(k("missing"), Rect::new(g.bar_x, 0.0, g.share_x + g.share_w, h), f, false, cx, &mut marks);
        shown(&mut marks, &subject, "value", f.look);
        shown(&mut marks, &subject, "bar", f.look);
    } else {
        marks.push(Mark::Fill { key: k("track"), rect: Tween::from(track), colour: cx.ink(st.track_ground), radius, corners: Corners::ROUND_RIGHT });
        let now = positive(&it.value.value());
        let fill = bar_fill(now, max, g.bar_w, st.min_bar);
        let then = c.next.filter(|n| n.spec.0.form == Form::Parts).and_then(|n| {
            let ncols = facts::Cols::of(&n.rows);
            let j = n.rows.position(&c.model.rows.rows()[i].key)?;
            let v = n.rows.cell(j, ncols.value).value()?;
            let look = printed(v, &n.spec.0.format).look;
            (qualified(look) == qualified(f.look) && look.is_missing() == f.look.is_missing()).then_some(())?;
            Some(bar_fill(positive(v), next_max?, g.bar_w, st.min_bar)).filter(|w| *w > 0.0)
        });
        let tween = |x0: f32, x1: f32, t0: f32, t1: f32| Tween::new(track.with_x(x0, x1), track.with_x(t0, t1));
        let opacity = match line.depth {
            0 => 1.0,
            1 => st.child_bar_opacity,
            _ => st.item_bar_opacity,
        };
        let segments = (line.depth == 0).then(|| segmented(c, &it, line.open)).flatten();
        if it.below_zero {
            shown_as(&mut marks, &subject, "bar", Shown::Withheld);
        } else if let Some(kids) = segments {
            let pv = now.unwrap_or(0.0);
            let drawn_kids: Vec<(usize, f32)> = kids
                .iter()
                .filter_map(|&kid| {
                    let kv = positive(&c.value(kid))?;
                    let w = (kv / pv) as f32 * fill;
                    (w > 0.0).then_some((kid, w))
                })
                .collect();
            let has_rest = matches!(&it.split, Split::Drawn { rest: Some(_) });
            let hovered_seg = c.state.list.hover.as_ref().and_then(|hov| drawn_kids.iter().find(|&&(kid, _)| Piece::Row(c.model.rows.rows()[kid].key.clone()) == *hov).map(|&(kid, _)| kid));
            let mut sx = g.bar_x;
            for (idx, &(kid, w)) in drawn_kids.iter().enumerate() {
                let is_last = idx + 1 == drawn_kids.len() && !has_rest;
                let kc = crate::layout::child_colour(colour, crate::layout::tint_of(&c.model.rows, &c.cols, kid), &st.segment_tint_ratios, cx);
                let shown_kc = if hovered_seg.is_some_and(|h| h != kid) { kc.with_alpha(st.segment_dim_opacity) } else { kc };
                let end = if is_last { (sx + w).min(g.bar_x + fill) } else { (sx + w - st.segment_gap).max(sx) };
                let seg = track.with_x(sx, end);
                let kkey = c.model.rows.rows()[kid].key.clone();
                let (kg, _) = group_key(&Piece::Row(kkey.clone()));
                marks.push(Mark::Area { piece: Piece::Row(kkey.clone()), rect: Tween::from(Rect::new(seg.x0, 0.0, seg.x1, h)) });
                marks.push(Mark::Own(Some(Piece::Row(kkey.clone()))));
                let (seg_r, seg_corners) = if is_last { (radius, Corners::ROUND_RIGHT) } else { (0.0, Corners::SQUARE) };
                marks.push(Mark::Fill { key: kg.child("segment"), rect: Tween::from(seg), colour: shown_kc, radius: seg_r, corners: seg_corners });
                let kv = c.value(kid);
                let kf = printed(&kv, &c.model.spec.0.format);
                if qualified(kf.look) || qualified(f.look) {
                    marks.push(Mark::Hatch { key: kg.child("segment-hatch"), rect: Tween::from(seg), radius: seg_r });
                }
                shown_as(&mut marks, &c.subject(kid), "segment", if qualified(kf.look) || qualified(f.look) { Shown::Partial } else { Shown::Exact });
                let kname = facts::name_of(c.model.rows.cell(kid, c.cols.name).text().unwrap_or(it.name)).drawn;
                let seg_w = seg.width();
                if !narrow && seg_w >= st.segment_label_min {
                    let room = (seg_w - st.segment_label_pad - st.segment_label_pad).max(0.0);
                    let full = format!("{kname} {}", kf.drawn);
                    let lt = cx.shape(&full, st.label_font, Some(room));
                    let lt = if !lt.truncated { Some(lt) } else {
                        let short = cx.shape(&kname, st.label_font, Some(room));
                        (!short.truncated).then_some(short)
                    };
                    if let Some(lt) = lt {
                        let on = crate::layout::on_fill(kc, cx);
                        marks.push(text_mark(kg.child("segment-label"), sx + st.segment_label_pad, 0.0, h, lt, on));
                    }
                }
                marks.push(Mark::Own(Some(line.piece.clone())));
                sx += w;
            }
            if has_rest && sx < g.bar_x + fill {
                marks.push(Mark::Hatch { key: k("rest"), rect: Tween::from(track.with_x(sx, g.bar_x + fill)), radius });
                shown_as(&mut marks, &subject, "split rest", Shown::Missing);
            }
            shown(&mut marks, &subject, "bar", f.look);
        } else if fill > 0.0 {
            let t1 = then.unwrap_or(fill);
            let rect = tween(g.bar_x, g.bar_x + fill, g.bar_x, g.bar_x + t1);
            marks.push(Mark::Fill { key: k("bar"), rect, colour: colour.with_alpha(opacity), radius, corners: Corners::ROUND_RIGHT });
            if qualified(f.look) {
                marks.push(Mark::Hatch { key: k("bar-hatch"), rect, radius });
            }
            shown(&mut marks, &subject, "bar", f.look);
        } else {
            shown(&mut marks, &subject, "bar", f.look);
        }
        if let Split::Withheld(_) = it.split {
            shown_as(&mut marks, &subject, "split", Shown::Withheld);
        }
        let v_font = match line.depth {
            0 => st.value_font,
            1 => st.name_font,
            _ => st.item_font,
        };
        value_text(c, &it.value.value(), g.value_x + g.value_w, 0.0, h, k("value"), v_font, ink.primary, g.val_tab, &mut marks);
        shown(&mut marks, &subject, "value", f.look);
        let drawn = if g.share_w > 0.0 { it.share.as_ref().map(|s| share_text(c, s, g.share_x + g.share_w, 0.0, h, k("share"), g.share_tab, &mut marks)).filter(|l| !l.is_missing()) } else { None };
        share_shown(c, &it, drawn, &mut marks);
    }
    (marks, item_spoken(c, &it))
}
