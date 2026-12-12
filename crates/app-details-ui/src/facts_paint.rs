use app_base::access::Node;
use app_base::details_layout::{CLOSE, HEADER, Laid, Part, dated, key, value_text};
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use widget_data::tooltip::{TipRow, Tooltip};

fn wrap(text: &dyn TextMeasure, words: &str, style: &scene_style::TypeStyle, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in words.split_whitespace() {
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if !line.is_empty() && text.width(&candidate, style) > width {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

fn under(row: &TipRow, w: f32, tokens: &Tokens, text: &dyn TextMeasure) -> Vec<String> {
    let pad = tokens.space.get(SpaceRole::Sm);
    let left = pad + if row.indent { tokens.space.get(SpaceRole::Lg) } else { 0.0 };
    let room = (w - left - pad).max(0.0);
    let (value, _) = value_text(&row.value);
    let label = tokens.type_scale.get(if row.strong { TypeRole::BodyStrong } else { TypeRole::Body });
    let figure = tokens.type_scale.get(TypeRole::Figure);
    if text.width(&row.label, &label) + pad + text.width(&value, &figure) <= room {
        return Vec::new();
    }
    wrap(text, &value, &label, room)
}

fn row_height(row: &TipRow, w: f32, tokens: &Tokens, c: &ChromeStyle, text: &dyn TextMeasure) -> f32 {
    (1 + under(row, w, tokens, text).len()) as f32 * c.detail_row_height
}

pub fn content_height(facts: &Tooltip, w: f32, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure) -> f32 {
    let c = &styles.chrome;
    facts.rows.iter().map(|row| row_height(row, w, tokens, c, text)).sum()
}

#[expect(clippy::too_many_arguments, reason = "one window's whole picture: its size, scroll, focus, facts and the shared style")]
pub fn lay(title: &str, facts: &Tooltip, size: (f32, f32), scroll: f32, focused: Option<Part>, ppp: f32, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure) -> Laid {
    let c = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let mut b = SceneBuilder::new();
    let frame = Rect::new(0.0, 0.0, w, h);
    crate::parts::panel(&mut b, Key::of("detail panel"), frame, pad, ppp.max(1.0), tokens);
    b.rect(Key::of("detail header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let close = Rect::new(w - header, 0.0, w, header);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let shaped = text.shape(title, &title_style, Some((close.x0 - pad - pad).max(0.0)));
    b.text(key(Part::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped)), &shaped, ink(ColourRole::TextPrimary));
    if focused == Some(Part::Close) {
        b.rect(Key::of("detail close focus"), close, &RectStyle::fill(ink(ColourRole::FillControlHover)));
        chrome_controls::scene::ring(&mut b, &chrome_controls::scene::Paint { c, tokens, scale: 1.0, opacity: 1.0 }, Key::of("detail close focus"), close, 0.0, true);
    }
    let cross = text.shape("×", &title_style, None);
    b.text(key(Part::Close), Point::new(close.x0 + f32::midpoint(close.width() - cross.width, 0.0), widget_core::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));
    let mut nodes = vec![
        Node { key: key(Part::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title.to_owned(), value: dated(facts), bounds: Rect::new(0.0, 0.0, close.x0, header) },
        Node { key: key(Part::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close },
    ];
    let mut hits = vec![(close, Part::Close), (Rect::new(0.0, 0.0, close.x0, header), Part::Title)];
    let mut top = header;
    if let Some(date) = dated(facts) {
        let style = tokens.type_scale.get(TypeRole::Label);
        let shaped = text.shape(&date, &style, Some(w - pad - pad));
        b.text(Key::of("detail date"), Point::new(pad, widget_core::ctx::baseline(top, c.detail_row_height, &shaped)), &shaped, ink(ColourRole::TextSecondary));
        top += c.detail_row_height;
    }
    let body = Rect::new(0.0, top, w, (h - pad).max(top));
    hits.push((body, Part::Body));
    let clip = b.clip(body);
    b.set_clip(clip);
    let label_style = tokens.type_scale.get(TypeRole::Body);
    let value_style = tokens.type_scale.get(TypeRole::Figure);
    let mut y = top - scroll;
    let indent = tokens.space.get(SpaceRole::Lg);
    for (at, row) in facts.rows.iter().enumerate() {
        let wrapped = under(row, w, tokens, text);
        let rh = (1 + wrapped.len()) as f32 * c.detail_row_height;
        let line = Rect::new(0.0, y, w, y + rh);
        let (value, missing) = value_text(&row.value);
        app_base::missing::met_value(&row.label, &row.value, row.hour.or(facts.hour));
        if line.y1 > body.y0 && line.y0 < body.y1 {
            let left = pad + if row.indent { indent } else { 0.0 };
            let value_ink = ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
            let first = c.detail_row_height;
            let strong = if row.strong { &title_style } else { &label_style };
            if wrapped.is_empty() {
                let shaped_value = text.shape(&value, &value_style, None);
                b.text(Key::of(("detail value", at)), Point::new(w - pad - shaped_value.width, widget_core::ctx::baseline(y, first, &shaped_value)), &shaped_value, value_ink);
                let label = text.shape(&row.label, strong, Some((w - pad - pad - pad - shaped_value.width - left).max(0.0)));
                b.text(key(Part::Row(at)), Point::new(left, widget_core::ctx::baseline(y, first, &label)), &label, ink(ColourRole::TextPrimary));
            } else {
                let label = text.shape(&row.label, strong, Some((w - left - pad).max(0.0)));
                b.text(key(Part::Row(at)), Point::new(left, widget_core::ctx::baseline(y, first, &label)), &label, ink(ColourRole::TextSecondary));
                for (n, words) in wrapped.iter().enumerate() {
                    let top = y + first * (n + 1) as f32;
                    let shaped = text.shape(words, strong, Some((w - left - pad).max(0.0)));
                    b.text(Key::of(("detail value", at, n)), Point::new(left, widget_core::ctx::baseline(top, first, &shaped)), &shaped, value_ink);
                }
            }
            if focused == Some(Part::Row(at)) {
                chrome_controls::scene::ring(&mut b, &chrome_controls::scene::Paint { c, tokens, scale: 1.0, opacity: 1.0 }, Key::of(("detail row focus", at)), line, tokens.focus_ring.row_radius, true);
            }
            if row.divider {
                b.rect(Key::of(("detail divider", at)), Rect::new(pad, line.y1 - ppp, w - pad, line.y1), &RectStyle::fill(ink(ColourRole::Hairline)));
            }
            hits.push((line, Part::Row(at)));
        }
        nodes.push(Node { key: key(Part::Row(at)), parent: None, role: egui::accesskit::Role::ListItem, actionable: false, name: row.label.clone(), value: Some(value), bounds: line });
        y += rh;
    }
    b.set_clip(scene_marks::ClipId::WIDGET);
    Laid { build: b.finish(), hits, nodes, body, content: content_height(facts, w, tokens, styles, text) }
}

