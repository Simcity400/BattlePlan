use scene_marks::{Build, Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, SpaceRole, Tokens, TypeRole};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};

pub const HEADER: f32 = app_state::details::HEADER;
pub const CLOSE: &str = "Close";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    Close,
    Body,
    Row(usize),
}

pub fn key(part: Part) -> Key {
    match part {
        Part::Title => Key::of("detail title"),
        Part::Close => Key::of("detail close"),
        Part::Body => Key::of("detail body"),
        Part::Row(at) => Key::of(("detail row", at)),
    }
}

pub struct Laid {
    pub build: Build,
    pub hits: Vec<(Rect, Part)>,
    pub nodes: Vec<crate::access::Node>,
    pub body: Rect,
    pub content: f32,
}

fn why(reason: &str) -> Option<&str> {
    (!reason.is_empty()).then_some(reason)
}

pub fn value_text(value: &TipValue) -> (String, Option<&str>, bool) {
    match value {
        TipValue::Figure(text) | TipValue::Text(text) => (text.clone(), None, false),
        TipValue::Partial { figure, reason } => (format!("{figure} ({})", widget_core::format::PARTIAL_LABEL), why(reason), false),
        TipValue::AtLeast { figure, reason } => (format!("≥ {figure}"), why(reason), false),
        TipValue::NotRecorded(reason) => (widget_core::format::NOT_RECORDED_LABEL.to_owned(), why(reason), true),
        TipValue::NotApplicable(reason) => (widget_core::format::NOT_APPLICABLE_LABEL.to_owned(), why(reason), true),
        TipValue::Pending(reason) => (widget_core::format::LOADING_LABEL.to_owned(), why(reason), true),
    }
}

fn row_height(row: &TipRow, first: f32) -> f32 {
    let reason = value_text(&row.value).1.is_some();
    if reason { first + first } else { first }
}

pub fn content_height(facts: &Tooltip, c: &ChromeStyle) -> f32 {
    facts.rows.iter().map(|row| row_height(row, c.detail_row_height)).sum()
}

pub fn dated(facts: &Tooltip) -> Option<String> {
    facts.hour.map(widget_core::date::format_date_time)
}

#[expect(clippy::too_many_arguments, reason = "one window's whole picture: its size, scroll, focus, facts and the shared style")]
pub fn lay(title: &str, facts: &Tooltip, size: (f32, f32), scroll: f32, focused: Option<Part>, ppp: f32, tokens: &Tokens, c: &ChromeStyle, text: &dyn TextMeasure) -> Laid {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let mut b = SceneBuilder::new();
    let frame = Rect::new(0.0, 0.0, w, h);
    b.rect(Key::of("detail panel"), frame, &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(pad).stroke(ppp.max(1.0), ink(ColourRole::HairlineStrong)));
    b.rect(Key::of("detail header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let close = Rect::new(w - header, 0.0, w, header);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let shaped = text.shape(title, &title_style, Some((close.x0 - pad - pad).max(0.0)));
    b.text(key(Part::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped)), &shaped, ink(ColourRole::TextPrimary));
    if focused == Some(Part::Close) {
        b.rect(Key::of("detail close focus"), close, &RectStyle::fill(ink(ColourRole::FillControlHover)).stroke(c.focus_stroke, ink(ColourRole::FocusRing)));
    }
    let cross = text.shape("×", &title_style, None);
    b.text(key(Part::Close), Point::new(close.x0 + f32::midpoint(close.width() - cross.width, 0.0), widget_core::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));
    let mut nodes = vec![
        crate::access::Node { key: key(Part::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title.to_owned(), value: dated(facts), bounds: Rect::new(0.0, 0.0, close.x0, header) },
        crate::access::Node { key: key(Part::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close },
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
    let quiet_style = tokens.type_scale.get(TypeRole::Label);
    let mut y = top - scroll;
    let indent = tokens.space.get(SpaceRole::Lg);
    for (at, row) in facts.rows.iter().enumerate() {
        let rh = row_height(row, c.detail_row_height);
        let line = Rect::new(0.0, y, w, y + rh);
        let (value, reason, missing) = value_text(&row.value);
        if line.y1 > body.y0 && line.y0 < body.y1 {
            let left = pad + if row.indent { indent } else { 0.0 };
            let shaped_value = text.shape(&value, &value_style, None);
            let value_ink = ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
            let first = c.detail_row_height;
            b.text(Key::of(("detail value", at)), Point::new(w - pad - shaped_value.width, widget_core::ctx::baseline(y, first, &shaped_value)), &shaped_value, value_ink);
            let label = text.shape(&row.label, if row.strong { &title_style } else { &label_style }, Some((w - pad - pad - pad - shaped_value.width - left).max(0.0)));
            b.text(key(Part::Row(at)), Point::new(left, widget_core::ctx::baseline(y, first, &label)), &label, ink(ColourRole::TextPrimary));
            if let Some(reason) = reason {
                let shaped = text.shape(reason, &quiet_style, Some((w - left - pad).max(0.0)));
                b.text(Key::of(("detail reason", at)), Point::new(left, widget_core::ctx::baseline(y + first, first, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            }
            if focused == Some(Part::Row(at)) {
                b.rect(Key::of(("detail row focus", at)), line, &RectStyle::fill(Color::hex(0x000000).with_alpha(0.0)).stroke(c.focus_stroke, ink(ColourRole::FocusRing)));
            }
            if row.divider {
                b.rect(Key::of(("detail divider", at)), Rect::new(pad, line.y1 - ppp, w - pad, line.y1), &RectStyle::fill(ink(ColourRole::Hairline)));
            }
            hits.push((line, Part::Row(at)));
        }
        let spoken = match reason {
            Some(reason) => format!("{value}, {reason}"),
            None => value,
        };
        nodes.push(crate::access::Node { key: key(Part::Row(at)), parent: None, role: egui::accesskit::Role::ListItem, actionable: false, name: row.label.clone(), value: Some(spoken), bounds: line });
        y += rh;
    }
    b.set_clip(scene_marks::ClipId::WIDGET);
    Laid { build: b.finish(), hits, nodes, body, content: content_height(facts, c) }
}
