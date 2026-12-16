use crate::{half, twice};
use chrome_controls::style::MapSizes;
use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};
use viewer_runtime::map_frame::{Card, Hud, Key, Look, Row};

pub(crate) fn paint(ui: &Ui, rect: Rect, points: f32, hud: &Hud, look: &Look) {
    let painter = ui.painter().with_clip_rect(rect);
    let p = points.max(look.sizes.hud_min_scale_ratio);
    if let Some(at) = hud.marker.filter(|at| rect.contains(*at)) {
        let radius = look.sizes.hud_card_dot_slot * p;
        let dot = look.sizes.hud_dot_radius * p;
        let width = p;
        painter.circle(at, radius, look.plate, Stroke::new(width, look.ink));
        painter.circle_filled(at, dot, look.ink);
    }
    let mut bottom = rect.bottom() - look.sizes.hud_bottom * p;
    if let Some(pill) = &hud.pill {
        let height = paint_pill(&painter, rect, bottom, &pill.text, pill.warning, pill.alpha, p, look);
        if height > 0.0 {
            bottom -= height + look.sizes.hud_stack_gap * p;
        }
    }
    if let Some(card) = &hud.card {
        paint_card(&painter, rect, bottom, card, p, look);
    }
}

fn fade(colour: Color32, alpha: f32) -> Color32 {
    let [r, g, b, a] = colour.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * alpha).round() as u8)
}

#[expect(clippy::too_many_arguments, reason = "pill layout, bounds, warning flag, fade, scale and semantic overlay style")]
fn paint_pill(painter: &Painter, bounds: Rect, bottom: f32, text: &str, warning: bool, alpha: f32, p: f32, look: &Look) -> f32 {
    let font = FontId::proportional(look.body_size * p);
    let pad_x = look.pill_pad_x * p;
    let pad_y = look.pill_pad_y * p;
    let dot = look.sizes.hud_dot_radius * p;
    let max_text = (bounds.width() - twice(twice(pad_x))).max(look.sizes.hud_pill_text_min_width * p);
    let ink = fade(look.ink, alpha);
    let galley = painter.layout(text.to_owned(), font, ink, max_text);
    let dot_space = if warning { pad_x } else { 0.0 };
    let width = (galley.size().x + dot_space + twice(pad_x)).min(bounds.width() - twice(pad_x));
    let height = (galley.size().y + twice(pad_y)).max(look.pill_height * p);
    let rect = Rect::from_min_size(Pos2::new(bounds.center().x - half(width), bottom - height), Vec2::new(width, height));
    painter.rect(
        rect,
        CornerRadius::same((look.pill_radius * p).round().clamp(0.0, f32::from(u8::MAX)) as u8),
        fade(look.plate, alpha),
        Stroke::new(1.0 * p, fade(look.border, alpha)),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + pad_x;
    if warning {
        painter.circle_filled(Pos2::new(x + dot, rect.center().y), dot, fade(look.warning_mark, alpha));
        x += dot_space;
    }
    let text_pos = Pos2::new(x, rect.center().y - half(galley.size().y));
    painter.galley(text_pos, galley, ink);
    height
}

fn paint_card(painter: &Painter, bounds: Rect, bottom: f32, card: &Card, p: f32, look: &Look) {
    let s = look.sizes;
    let Card { title, subtitle, metric, warn, rows } = card;
    let columns = s.hud_card_columns_count.max(1);
    let two_cols = bounds.width() >= s.hud_card_two_column_min_width * p;
    let pad = s.hud_card_pad * p;
    let col_gap = s.hud_card_column_gap * p;
    let row_gap = s.hud_card_row_gap * p;
    let row_h = s.hud_card_row_height * p;
    let key_col = s.hud_card_key_column * p;
    let col_w = key_col + s.hud_card_label_column * p;
    let inner_w = if two_cols { (twice(col_w) + col_gap).min(s.hud_card_max_width * p - twice(pad)) } else { col_w }
        .min((bounds.width() - s.hud_card_edge * p - twice(pad)).max(s.hud_card_min_width * p));
    let card_w = inner_w + twice(pad);
    let row_count = if two_cols { rows.len().div_ceil(columns) } else { rows.len() };
    let head_h = s.hud_card_head_height * p;
    let head_gap = s.hud_card_head_gap * p;
    let grid_h = if row_count == 0 { 0.0 } else { row_count as f32 * row_h + (row_count - 1) as f32 * row_gap };
    let card_h = pad + head_h + head_gap + grid_h + pad;
    let rect = Rect::from_min_size(Pos2::new(bounds.center().x - half(card_w), bottom - card_h), Vec2::new(card_w, card_h));
    painter.rect(rect, CornerRadius::same((s.hud_card_radius * p).round() as u8), look.plate, Stroke::new(1.0 * p, look.border), StrokeKind::Inside);
    let left = rect.left() + pad;
    let mut y = rect.top() + pad;
    let title_galley = painter.layout_no_wrap(title.clone(), FontId::proportional(look.title_size * p), look.ink);
    let title_w = title_galley.size().x;
    painter.galley(Pos2::new(left, y), title_galley, look.ink);
    let metric_galley = metric.as_ref().map(|metric| painter.layout_no_wrap(metric.clone(), FontId::proportional(look.body_size * p), look.quiet_ink));
    let metric_reserve = metric_galley.as_ref().map_or(0.0, |galley| galley.size().x + s.hud_card_metric_gap * p);
    if let Some(m_galley) = metric_galley {
        let mx = rect.right() - pad - m_galley.size().x;
        painter.galley(Pos2::new(mx, y + 1.0 * p), m_galley, look.quiet_ink);
    }
    if !subtitle.is_empty() {
        let mut sx = left + title_w + s.hud_card_title_gap * p;
        let max_right = rect.right() - pad - metric_reserve;
        let slot = s.hud_card_dot_slot * p;
        if *warn && sx + slot < max_right {
            let dot = s.hud_dot_radius * p;
            painter.circle_filled(Pos2::new(sx + dot, y + s.hud_card_dot_drop * p), dot, look.warning_mark);
            sx += slot;
        }
        let avail = (max_right - sx).max(0.0);
        if avail >= s.hud_card_subtitle_min_width * p {
            let sub_font = FontId::proportional(look.body_size * p);
            let sub_galley = fit_single_line(painter, subtitle, sub_font, look.quiet_ink, avail);
            painter.galley(Pos2::new(sx, y + 1.0 * p), sub_galley, look.quiet_ink);
        }
    }
    y += head_h + head_gap;
    let slot_w = if two_cols { half(inner_w - col_gap) } else { inner_w };
    for (index, item) in rows.iter().enumerate() {
        let (col, r) = if two_cols { (index % columns, index / columns) } else { (0, index) };
        let rx = left + col as f32 * (slot_w + col_gap);
        let ry = y + r as f32 * (row_h + row_gap);
        paint_row(painter, rx, ry, row_h, key_col, item, p, look);
    }
}

fn fit_single_line(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_width {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut low, mut high) = (0usize, chars.len());
    while low < high {
        let mid = low.midpoint(high + 1);
        let candidate = format!("{}…", chars[..mid].iter().collect::<String>().trim_end());
        if painter.layout_no_wrap(candidate, font.clone(), color).size().x <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let fitted = if low == 0 { "…".to_owned() } else { format!("{}…", chars[..low].iter().collect::<String>().trim_end()) };
    painter.layout_no_wrap(fitted, font, color)
}

#[expect(clippy::too_many_arguments, reason = "row origin, geometry, key column, content, scale and semantic overlay style")]
fn paint_row(painter: &Painter, x: f32, y: f32, row_h: f32, key_col: f32, item: &Row, p: f32, look: &Look) {
    let s: MapSizes = look.sizes;
    let mut cx = x;
    let cy = y + half(row_h);
    let key_h = s.hud_key_height * p;
    let key_font = FontId::proportional(look.label_size * p);
    for key in &item.keys {
        match key {
            Key::Cap(text) => {
                let galley = painter.layout_no_wrap(text.clone(), key_font.clone(), look.ink);
                let w = (galley.size().x + s.hud_key_pad_x * p).max(s.hud_key_min_width * p);
                let cap = Rect::from_min_size(Pos2::new(cx, cy - half(key_h)), Vec2::new(w, key_h));
                painter.rect(cap, CornerRadius::same((s.hud_key_radius * p).round() as u8), look.key_fill, Stroke::new(1.0 * p, look.key_border), StrokeKind::Inside);
                painter.galley(Pos2::new(cap.center().x - half(galley.size().x), cy - half(galley.size().y)), galley, look.ink);
                cx += w + s.hud_key_gap * p;
            }
            Key::Note(text) => {
                let galley = painter.layout_no_wrap(text.clone(), key_font.clone(), look.quiet_ink);
                let w = galley.size().x;
                painter.galley(Pos2::new(cx + s.hud_note_lead * p, cy - half(galley.size().y)), galley, look.quiet_ink);
                cx += w + s.hud_note_gap * p;
            }
        }
    }
    let label_x = (x + key_col).max(cx + s.hud_label_gap * p);
    painter.text(Pos2::new(label_x, cy), Align2::LEFT_CENTER, &item.label, FontId::proportional(look.body_size * p), look.ink);
}
