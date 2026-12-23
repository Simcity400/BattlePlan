use app_kit::access::Node;
use app_kit::details_layout::{CLOSE, Laid, Paint, Part, dated, key, value_text};
use scene_marks::{ClipId, Color, Corners, Key, Point, Rect, RectStyle, SceneBuilder, ShapedText};
use scene_style::{ColourRole, TypeRole};
use widget_core::Resolve;
use widget_core::ctx::{Ctx, baseline};
use widget_core::icons::{self, Icon};
use widget_data::tooltip::{Share, TipRow, TipValue};

use crate::parts::{Kit, Pointer, half, twice};

struct Columns {
    cells: Vec<(f32, f32)>,
    mix: f32,
    label: f32,
}

impl Columns {
    fn of(rows: &[TipRow], width: f32, cx: &Ctx<'_>) -> Option<Self> {
        let (f, c) = (&cx.styles.frame, &cx.styles.chrome);
        let ruled: Vec<&TipRow> = rows.iter().filter(|row| !row.cells.is_empty()).collect();
        let count = ruled.iter().map(|row| row.cells.len()).max()?;
        let widest = |text: &dyn Fn(&TipRow) -> Option<(String, TypeRole)>| ruled.iter().filter_map(|row| text(row)).map(|(text, role)| cx.text.width(&text, &cx.ty(role))).fold(0.0, f32::max).ceil();
        let figures = widest(&|row| (!heads(row)).then(|| (value_text(&row.value).0, value_role(row))));
        let mix = width - f.body_pad_x - figures - f.title_gap - c.detail_mix_width;
        let mut x = mix;
        let mut cells: Vec<(f32, f32)> = (0..count)
            .rev()
            .map(|at| {
                let room = widest(&|row| row.cells.get(at).map(|cell| (cell.clone(), cell_role(row))));
                x -= c.dossier_column_gap + room;
                (x, room)
            })
            .collect();
        cells.reverse();
        Some(Self { cells, mix, label: x - c.dossier_column_gap })
    }
}

fn heads(row: &TipRow) -> bool {
    row.divider && !row.cells.is_empty()
}

fn cell_role(row: &TipRow) -> TypeRole {
    if heads(row) { TypeRole::LabelStrong } else { TypeRole::Body }
}

fn label_role(row: &TipRow) -> TypeRole {
    if row.strong { TypeRole::BodyStrong } else { cell_role(row) }
}

fn value_role(row: &TipRow) -> TypeRole {
    match row.value {
        TipValue::Figure(_) => TypeRole::DataStrong,
        _ => cell_role(row),
    }
}

struct Entry {
    line: usize,
    x: f32,
    name: ShapedText,
    figure: ShapedText,
    colour: Color,
}

fn entries(mix: &[Share], (left, right): (f32, f32), cx: &Ctx<'_>) -> Vec<Entry> {
    let l = &cx.styles.legend;
    let (mut line, mut x) = (0, left);
    mix.iter()
        .map(|share| {
            let name = cx.shape(&share.name, TypeRole::Label, None);
            let figure = cx.shape(&share.figure, TypeRole::LabelFigure, None);
            let width = l.swatch + l.swatch_gap + name.width + l.swatch_gap + figure.width;
            if x > left && x + width > right {
                (line, x) = (line + 1, left);
            }
            let at = x;
            x += width + l.entry_gap;
            Entry { line, x: at, name, figure, colour: share.paint.resolve(cx.tokens) }
        })
        .collect()
}

fn mix_bar(b: &mut SceneBuilder, k: Key, rect: Rect, mix: &[Share], cx: &Ctx<'_>) {
    let total: u64 = mix.iter().map(|share| share.amount).sum();
    let Some(last) = mix.len().checked_sub(1).filter(|_| total > 0) else { return };
    let gap = cx.hairline();
    let room = (rect.width() - gap * last as f32).max(0.0);
    let least = twice(gap);
    let mut widths: Vec<f32> = mix.iter().map(|share| (share.amount as f64 / total as f64) as f32 * room).collect();
    let short: f32 = widths.iter().map(|width| (least - width).max(0.0)).sum();
    if let Some(widest) = (0..widths.len()).max_by(|&a, &b| widths[a].total_cmp(&widths[b])) {
        for width in &mut widths {
            *width = width.max(least);
        }
        widths[widest] -= short;
    }
    let mut x = rect.x0;
    for (at, (share, width)) in mix.iter().zip(widths).enumerate() {
        let corners = match (at == 0, at == last) {
            (true, true) => Corners::ROUND,
            (true, false) => Corners::ROUND_LEFT,
            (false, true) => Corners::ROUND_RIGHT,
            (false, false) => Corners::SQUARE,
        };
        b.rect(k.child(at), Rect::new(x, rect.y0, x + width, rect.y1), &RectStyle::fill(share.paint.resolve(cx.tokens)).radius(cx.radius(cx.styles.legend.swatch_radius).min(half(rect.height()))).corners(corners));
        x += width + gap;
    }
}

fn mix_words(mix: &[Share]) -> String {
    mix.iter().map(|share| format!("{} {}", share.name, share.figure)).collect::<Vec<_>>().join(", ")
}

fn spoken(row: &TipRow, value: &str) -> String {
    let cells = row.cells.iter().filter(|cell| !cell.is_empty()).cloned();
    let aside = row.aside.as_ref().map(|(_, aside)| aside.clone());
    let mix = (!row.mix.is_empty()).then(|| mix_words(&row.mix));
    aside.into_iter().chain(cells).chain((!value.is_empty()).then(|| value.to_owned())).chain(mix).collect::<Vec<_>>().join(" \u{b7} ")
}

struct Row {
    lead: f32,
    height: f32,
    left: f32,
    right: f32,
    value_width: f32,
    under: bool,
    wrapped_label: Vec<ShapedText>,
    wrapped_value: Vec<ShapedText>,
    legend: Vec<Entry>,
    link: bool,
}

impl Row {
    fn measure(rows: &[TipRow], at: usize, width: f32, link: bool, cx: &Ctx<'_>) -> Self {
        let (f, c) = (&cx.styles.frame, &cx.styles.chrome);
        let row = &rows[at];
        let line = c.detail_row_height;
        let lead = if at > 0 && row.strong && !row.indent { f.body_pad_bottom } else { 0.0 };
        let indent = if row.indent { f.title_gap } else { 0.0 };
        let art = if row.art.is_some() { f.chip_flag_w + f.country_gap } else { 0.0 };
        let left = f.body_pad_x + indent + art;
        let right = width - f.body_pad_x - if link { f.chevron_size + f.control_gap } else { 0.0 };
        let room = (right - left).max(0.0);
        let (words, _) = value_text(&row.value);
        let lw = cx.text.width(&row.label, &cx.ty(label_role(row)));
        let vw = cx.text.width(&words, &cx.ty(value_role(row)));
        let single = !row.cells.is_empty() || !row.mix.is_empty();
        let under = !single && !words.is_empty() && !row.label.is_empty() && lw + f.title_gap + vw > room;
        let wrapped_label = if !single && lw > room { cx.wrap(&row.label, label_role(row), room) } else { Vec::new() };
        let wrapped_value = if !single && vw > room { cx.wrap(&words, value_role(row), room) } else { Vec::new() };
        let legend = if row.cells.is_empty() { entries(&row.mix, (left, right), cx) } else { Vec::new() };
        let first = wrapped_label.len().max(1);
        let lines = if under { first + wrapped_value.len().max(1) } else { first.max(wrapped_value.len()) };
        let mix = legend.last().map_or(0.0, |last| f.body_pad_bottom + c.detail_mix_height + (last.line + 1) as f32 * cx.styles.legend.row_height + f.body_pad_bottom);
        Self { lead, height: lead + lines as f32 * line + mix, left, right, value_width: vw, under, wrapped_label, wrapped_value, legend, link }
    }
}

fn header(b: &mut SceneBuilder, paint: &Paint<'_>, kit: &Kit<'_>, cx: &Ctx<'_>, (nodes, wants): (&mut Vec<(Part, Node)>, &mut Vec<widget_core::flag::Wanted>), content_height: f32) -> f32 {
    let f = &cx.styles.frame;
    let w = paint.size.0;
    let close = Rect::from_size(w - f.header_pad_right - f.control_height, half(f.header_height - f.control_height), f.control_height, f.control_height);
    let left = f.header_pad_left + paint.facts.art.as_ref().map_or(0.0, |_| f.chip_flag_w + f.country_gap);
    let available = (close.x0 - left - f.title_gap).max(0.0);
    let date = dated(paint.facts);
    let summary = date.as_ref().map(|s| cx.shape(s, f.summary_font, Some(available)));
    let title = cx.wrap(paint.title, f.title_font, available);
    let row_h = cx.styles.chrome.detail_row_height;
    let stacked = summary.as_ref().is_some_and(|stamp| title.len() > 1 || title.first().is_some_and(|t| t.width + stamp.width + f.title_gap > available));
    let extra = title.len().saturating_sub(1) + usize::from(stacked);
    let h = f.header_height + extra as f32 * row_h;
    let c = &cx.styles.chrome;
    let height = paint.size.1.min(h + content_height);
    crate::plate::plate(b, Key::of("detail plate"), Rect::new(0.0, 0.0, w, height), cx.tokens, cx.tokens.radius.get(c.overlay_radius), scene_style::FloatingSurface::Popup, true);
    let first = half(f.header_height - row_h);
    if let Some(picture) = &paint.facts.art {
        let art = widget_core::flag::Look { tokens: cx.tokens, styles: cx.styles, atlas: cx.art };
        let rect = Rect::from_size(f.header_pad_left, half(f.header_height - f.chip_flag_h), f.chip_flag_w, f.chip_flag_h);
        wants.push(widget_core::flag::flag(b, &art, Key::of("detail title art"), rect, picture));
    }
    for (at, line) in title.iter().enumerate() {
        let top = first + at as f32 * row_h;
        b.text(key(Part::Title).child(at), Point::new(left, baseline(top, row_h, line)), line, cx.ink(f.title_ink));
    }
    if let Some(stamp) = &summary {
        let x = if stacked { left } else { close.x0 - f.title_gap - stamp.width };
        b.text(Key::of("detail date"), Point::new(x, baseline(first + extra as f32 * row_h, row_h, stamp)), stamp, cx.ink(f.summary_ink));
    }
    let bounds = Rect::new(0.0, 0.0, close.x0, h);
    nodes.push((Part::Title, Node { key: key(Part::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: paint.title.to_owned(), value: date, bounds }));
    let pointer = Pointer { hovered: paint.hovered == Some(Part::Close), pressed: false };
    let mut button = kit.icon_button(b, key(Part::Close), close, Icon::Close, CLOSE, true, paint.focus == Some(Part::Close), pointer);
    button.bounds = Rect::new(close.x0, 0.0, w, f.header_height);
    nodes.push((Part::Close, button));
    b.rect(Key::of("detail header rule"), Rect::new(0.0, h - cx.hairline(), w, h), &RectStyle::fill(cx.ink(ColourRole::Hairline)));
    h
}

pub fn lay(paint: &Paint<'_>, cx: &Ctx<'_>) -> Laid {
    let (w, h) = paint.size;
    let facts = paint.facts;
    let f = &cx.styles.frame;
    let c = &cx.styles.chrome;
    let kit = Kit { tokens: cx.tokens, styles: cx.styles, text: &cx.text };
    let art = widget_core::flag::Look { tokens: cx.tokens, styles: cx.styles, atlas: cx.art };
    let mut nodes = Vec::new();
    let mut wants = Vec::new();
    let mut b = SceneBuilder::new();
    let mut row_edges = vec![f.body_pad_top];
    let line_h = c.detail_row_height;
    let columns = Columns::of(&facts.rows, w, cx);
    let mut y = f.body_pad_top;
    let rows: Vec<_> = (0..facts.rows.len()).map(|at| {
        let measured = Row::measure(&facts.rows, at, w, (paint.linked)(at), cx);
        y += measured.height;
        row_edges.push(y);
        measured
    }).collect();
    let content_height = y + f.body_pad_bottom;
    let mut pictured = Vec::new();
    let top = header(&mut b, paint, &kit, cx, (&mut nodes, &mut pictured), content_height);
    wants.extend(pictured.into_iter().flatten());
    let height = h.min(top + content_height);
    let body = Rect::new(0.0, top, w, height);
    let scroll = paint.scroll.clamp(0.0, (content_height - body.height()).max(0.0));
    let clip = b.clip(Rect::new(body.x0, body.y0, body.x1, (body.y1 - f.body_pad_bottom).max(body.y0)));
    b.set_clip(clip);
    for (at, measured) in rows.iter().enumerate() {
        let row = &facts.rows[at];
        let part = Part::Row(at);
        let k = key(part);
        let y = top + row_edges[at] + measured.lead - scroll;
        let bottom = top + row_edges[at + 1] - scroll;
        let bounds = Rect::new(0.0, y.max(top), w, bottom.min(height));
        if bounds.is_empty() {
            continue;
        }
        let (value, missing) = value_text(&row.value);
        let line = Rect::new(half(f.body_pad_x), y, w - half(f.body_pad_x), bottom);
        if measured.link {
            if paint.hovered == Some(part) {
                b.rect(k.child("hover"), line, &RectStyle::fill(cx.ink(c.row_hover_band)).radius(cx.tokens.radius.get(c.control_radius)));
            }
            let glyph = f.chevron_size;
            let rect = Rect::from_size(w - f.body_pad_x - glyph, y + half(line_h - glyph), glyph, glyph);
            icons::draw_marks(&mut b, k.child("link"), rect, Icon::ChevronRight, cx.ink(ColourRole::Accent));
        }
        let vy = if measured.under { y + measured.wrapped_label.len().max(1) as f32 * line_h } else { y };
        let art_by_value = row.art.is_some() && !row.indent && !value.is_empty();
        let right_align = !measured.under && !row.label.is_empty();
        if let Some(picture) = &row.art {
            let ih = if picture.is_flag() { f.chip_flag_h } else { f.chip_flag_w };
            let before = if art_by_value && right_align { measured.right - measured.value_width } else { measured.left };
            let top = if art_by_value { vy } else { y };
            let rect = Rect::from_size(before - f.country_gap - f.chip_flag_w, top + half(line_h - ih), f.chip_flag_w, ih);
            wants.extend(widget_core::flag::flag(&mut b, &art, k.child("art"), rect, picture));
        }
        let ruled = columns.as_ref().filter(|_| !row.cells.is_empty());
        let noted = columns.is_some() && ruled.is_none() && row.indent;
        let named = row.strong || (value.is_empty() && !noted) || (row.indent && (row.art.is_some() || ruled.is_some()));
        let label_ink = if named { ColourRole::TextPrimary } else { ColourRole::TextSecondary };
        let value_ink = if missing { ColourRole::TextTertiary } else if measured.link { ColourRole::Accent } else if heads(row) || !measured.legend.is_empty() { ColourRole::TextSecondary } else { ColourRole::TextPrimary };
        let mut draw = |k: Key, words: &str, role, lines: &[ShapedText], top: f32, (left, right): (Option<f32>, f32), ink| {
            if words.is_empty() { return 0.0; }
            let single;
            let lines = if lines.is_empty() {
                single = cx.shape(words, role, Some((right - left.unwrap_or(measured.left)).max(0.0)));
                std::slice::from_ref(&single)
            } else { lines };
            for (i, line) in lines.iter().enumerate() {
                let x = left.unwrap_or(right - line.width);
                let top = top + i as f32 * line_h;
                b.text(k.child(i), Point::new(x, baseline(top, line_h, line)), line, cx.ink(ink));
            }
            lines.iter().map(|line| line.width).fold(0.0, f32::max)
        };
        let label_x = if art_by_value { f.body_pad_x } else { measured.left };
        let label_end = ruled.map_or(measured.right, |columns| columns.label);
        let used = draw(k, &row.label, label_role(row), &measured.wrapped_label, y, (Some(label_x), label_end), label_ink);
        if let Some((_, aside)) = &row.aside {
            draw(k.child("aside"), aside, TypeRole::Body, &[], y, (Some(label_x + used + f.title_gap), label_end), ColourRole::TextSecondary);
        }
        for (i, (cell, (x, room))) in row.cells.iter().zip(ruled.into_iter().flat_map(|columns| columns.cells.iter().copied())).enumerate() {
            draw(k.child(("cell", i)), cell, cell_role(row), &[], y, (Some(x), x + room), ColourRole::TextSecondary);
        }
        if !missing || row.label != value {
            draw(k.child("value"), &value, value_role(row), &measured.wrapped_value, vy, ((!right_align).then_some(measured.left), measured.right), value_ink);
        }
        if let Some(columns) = ruled {
            let bar = Rect::from_size(columns.mix, y + half(line_h - c.detail_mix_height), c.detail_mix_width, c.detail_mix_height);
            mix_bar(&mut b, k.child("mix"), bar, &row.mix, cx);
        } else if !measured.legend.is_empty() {
            let bar = Rect::new(measured.left, y + line_h + f.body_pad_bottom, measured.right, y + line_h + f.body_pad_bottom + c.detail_mix_height);
            mix_bar(&mut b, k.child("mix"), bar, &row.mix, cx);
            let l = &cx.styles.legend;
            for (i, entry) in measured.legend.iter().enumerate() {
                let top = bar.y1 + half(f.body_pad_bottom) + entry.line as f32 * l.row_height;
                let k = k.child(("class", i));
                b.rect(k, Rect::from_size(entry.x, top + half(l.row_height - l.swatch), l.swatch, l.swatch), &widget_core::paint::swatch(entry.colour, cx.radius(l.swatch_radius).min(l.swatch_radius_max), cx));
                let x = entry.x + l.swatch + l.swatch_gap;
                b.text(k.child("name"), Point::new(x, baseline(top, l.row_height, &entry.name)), &entry.name, cx.ink(ColourRole::TextSecondary));
                b.text(k.child("figure"), Point::new(x + entry.name.width + l.swatch_gap, baseline(top, l.row_height, &entry.figure)), &entry.figure, cx.ink(ColourRole::TextPrimary));
            }
        }
        if paint.focus == Some(part) {
            kit.ring(&mut b, k, line);
        }
        if row.divider || facts.rows.get(at + 1).is_some_and(|next| next.strong && !next.indent && !row.strong) {
            b.rect(k.child("divider"), Rect::new(f.body_pad_x, bottom - cx.hairline(), w - f.body_pad_x, bottom), &RectStyle::fill(cx.ink(ColourRole::Hairline)));
        }
        nodes.push((part, Node { key: k, parent: None, role: egui::accesskit::Role::ListItem, actionable: false, name: row.label.clone(), value: Some(spoken(row, &value)), bounds }));
    }
    b.set_clip(ClipId::WIDGET);
    kit.scrollbar(&mut b, body, scroll, content_height);
    Laid { build: b.finish(), nodes, body, content_height, scroll, row_edges, wants }
}
