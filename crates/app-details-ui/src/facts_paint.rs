use app_base::access::Node;
use app_base::details_layout::{CLOSE, Laid, Paint, Part, dated, key, value_text};
use scene_marks::{ClipId, Key, Point, Rect, RectStyle, SceneBuilder, ShapedText};
use scene_style::{ColourRole, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::icons::{self, Icon};
use widget_data::tooltip::{TipRow, TipValue};

use crate::parts::{Kit, Pointer, half};

struct Row {
    left: f32,
    right: f32,
    label: TypeRole,
    value: TypeRole,
    value_width: f32,
    under: bool,
    wrapped_label: Vec<ShapedText>,
    wrapped_value: Vec<ShapedText>,
    link: bool,
}

impl Row {
    fn measure(row: &TipRow, width: f32, link: bool, cx: &Ctx<'_>) -> Self {
        let f = &cx.styles.frame;
        let indent = if row.indent { f.title_gap } else { 0.0 };
        let art = if row.art.is_some() { f.chip_flag_w + f.control_gap } else { 0.0 };
        let left = f.body_pad_x + indent + art;
        let right = width - f.body_pad_x - if link { f.chevron_size + f.control_gap } else { 0.0 };
        let room = (right - left).max(0.0);
        let label = if row.strong { TypeRole::BodyStrong } else { TypeRole::Body };
        let value = match row.value {
            TipValue::Figure(_) | TipValue::Partial { .. } => TypeRole::DataStrong,
            _ => TypeRole::Body,
        };
        let (words, _) = value_text(&row.value);
        let lw = cx.text.width(&row.label, &cx.ty(label));
        let vw = cx.text.width(&words, &cx.ty(value));
        let under = !words.is_empty() && !row.label.is_empty() && lw + f.title_gap + vw > room;
        let wrapped_label = if lw > room { cx.wrap(&row.label, label, room) } else { Vec::new() };
        let wrapped_value = if vw > room { cx.wrap(&words, value, room) } else { Vec::new() };
        Self { left, right, label, value, value_width: vw, under, wrapped_label, wrapped_value, link }
    }

    fn lines(&self) -> usize {
        let first = self.wrapped_label.len().max(1);
        if self.under { first + self.wrapped_value.len().max(1) } else { first.max(self.wrapped_value.len()) }
    }
}

fn header(b: &mut SceneBuilder, paint: &Paint<'_>, kit: &Kit<'_>, cx: &Ctx<'_>, nodes: &mut Vec<(Part, Node)>, content_height: f32) -> f32 {
    let f = &cx.styles.frame;
    let w = paint.size.0;
    let close = Rect::from_size(w - f.header_pad_right - f.control_height, half(f.header_height - f.control_height), f.control_height, f.control_height);
    let available = (close.x0 - f.header_pad_left - f.title_gap).max(0.0);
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
    for (at, line) in title.iter().enumerate() {
        let top = first + at as f32 * row_h;
        b.text(key(Part::Title).child(at), Point::new(f.header_pad_left, baseline(top, row_h, line)), line, cx.ink(f.title_ink));
    }
    if let Some(stamp) = &summary {
        let x = if stacked { f.header_pad_left } else { close.x0 - f.title_gap - stamp.width };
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
    let mut y = f.body_pad_top;
    let rows: Vec<_> = facts.rows.iter().enumerate().map(|(at, row)| {
        let measured = Row::measure(row, w, (paint.linked)(at), cx);
        y += measured.lines() as f32 * line_h;
        row_edges.push(y);
        measured
    }).collect();
    let content_height = y + f.body_pad_bottom;
    let top = header(&mut b, paint, &kit, cx, &mut nodes, content_height);
    let height = h.min(top + content_height);
    let body = Rect::new(0.0, top, w, height);
    let scroll = paint.scroll.clamp(0.0, (content_height - body.height()).max(0.0));
    let clip = b.clip(body);
    b.set_clip(clip);
    for (at, measured) in rows.iter().enumerate() {
        let row = &facts.rows[at];
        let part = Part::Row(at);
        let k = key(part);
        let y = top + row_edges[at] - scroll;
        let bottom = top + row_edges[at + 1] - scroll;
        let bounds = Rect::new(0.0, y.max(top), w, bottom.min(height));
        if bounds.is_empty() {
            continue;
        }
        let (value, missing) = value_text(&row.value);
        app_base::missing::met_value(&row.label, &row.value, row.hour.or(facts.hour));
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
            let rect = Rect::from_size(before - f.control_gap - f.chip_flag_w, top + half(line_h - ih), f.chip_flag_w, ih);
            wants.extend(widget_core::flag::flag(&mut b, &art, k.child("art"), rect, picture));
        }
        let room = (measured.right - measured.left).max(0.0);
        let label_ink = if row.strong || value.is_empty() || (row.indent && row.art.is_some()) { ColourRole::TextPrimary } else { ColourRole::TextSecondary };
        let value_ink = if missing { ColourRole::TextTertiary } else if measured.link { ColourRole::Accent } else { ColourRole::TextPrimary };
        let mut draw = |k: Key, words: &str, role, lines: &[ShapedText], top: f32, left: Option<f32>, ink| {
            if words.is_empty() { return; }
            let single;
            let lines = if lines.is_empty() {
                single = cx.shape(words, role, Some(room));
                std::slice::from_ref(&single)
            } else { lines };
            for (i, line) in lines.iter().enumerate() {
                let x = left.unwrap_or(measured.right - line.width);
                let top = top + i as f32 * line_h;
                b.text(k.child(i), Point::new(x, baseline(top, line_h, line)), line, cx.ink(ink));
            }
        };
        let label_x = if art_by_value { f.body_pad_x } else { measured.left };
        draw(k, &row.label, measured.label, &measured.wrapped_label, y, Some(label_x), label_ink);
        if !missing || row.label != value {
            draw(k.child("value"), &value, measured.value, &measured.wrapped_value, vy, (!right_align).then_some(measured.left), value_ink);
        }
        if paint.focus == Some(part) {
            kit.ring(&mut b, k, line);
        }
        if row.divider || facts.rows.get(at + 1).is_some_and(|next| next.strong && !next.indent && !row.strong) {
            b.rect(k.child("divider"), Rect::new(f.body_pad_x, bottom - cx.hairline(), w - f.body_pad_x, bottom), &RectStyle::fill(cx.ink(ColourRole::Hairline)));
        }
        nodes.push((part, Node { key: k, parent: None, role: egui::accesskit::Role::ListItem, actionable: false, name: row.label.clone(), value: Some(value), bounds }));
    }
    b.set_clip(ClipId::WIDGET);
    kit.scrollbar(&mut b, body, scroll, content_height);
    Laid { build: b.finish(), nodes, body, content_height, scroll, row_edges, wants }
}

