use app_base::access;
use crate::controls::{self, Icon};
use app_details::details::game::{Hit, Laid, Look, actionable, control, hour_text, key, panel_origin, region_key, region_name, region_value, role, tooltip_line};
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, SpaceRole, Tokens, TypeRole};

use crate::parts::{half, twice};

pub fn lay(look: &Look<'_>, size: (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid) {
    let Look { title, held, tokens, styles, text } = *look;
    let pilled = widget_core::ctx::Measure::new(text, tokens);
    let text: &dyn scene_marks::TextMeasure = &pilled;
    let said = scene_marks::spoken(title);
    let chrome = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let pad = tokens.space.get(SpaceRole::Sm);
    let mut b = SceneBuilder::new();
    let mut f = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let kit = controls::Look { tokens, styles, text };
    let label_style = tokens.type_scale.get(chrome.tooltip_font);
    let body = Rect::new(0.0, 0.0, w, h);
    let shown = held.shown.as_ref().filter(|_| held.failed.is_none());
    let note = held.note().map(str::to_owned);
    if shown.is_none() {
        crate::parts::panel(&mut b, Key::of("game panel"), body, pad, chrome.control_stroke, tokens);
        if let Some(note) = &note {
            let shaped = text.shape(note, &tokens.type_scale.get(TypeRole::Body), Some((w - twice(pad)).max(0.0)));
            b.text(key(Hit::Body).child("note"), Point::new(half(w - shaped.width), widget_core::ctx::baseline(0.0, h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
        }
    }
    hits.push((body, Hit::Body));
    let value = match shown {
        Some(_) => held.shown_hour().map(hour_text),
        None => note,
    };
    nodes.push(access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: said.clone().into_owned(), value, bounds: body });

    let mut anchor = None;
    if let Some(shown) = shown {
        let [ox, oy] = panel_origin(body, shown.composition.logical_size, shown.scale);
        let place = |[x, y, w, h]: [f32; 4]| Rect::new(ox + x * shown.scale, oy + y * shown.scale, ox + (x + w) * shown.scale, oy + (y + h) * shown.scale);
        let clip = f.clip(body);
        f.set_clip(clip);
        for (at, placeholder) in shown.composition.placeholders.iter().enumerate() {
            let rect = place(placeholder.rect);
            f.rect(Key::of(("game placeholder", at)), rect, &RectStyle::fill(ink(chrome.placeholder_band)).stroke(chrome.control_stroke, ink(chrome.quiet_ink)));
            let shaped = text.shape(&placeholder.label, &label_style, Some(rect.width().max(0.0)));
            f.text(Key::of(("game placeholder label", at)), Point::new(rect.x0, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, ink(chrome.quiet_ink));
        }
        for (at, region) in shown.composition.regions.iter().enumerate() {
            if control(region).is_none() {
                continue;
            }
            let rect = place(region.rect);
            if held.ring(Hit::Region(at)) {
                controls::ring(&mut f, &kit, Key::of(("game region focus", at)), rect);
            }
            if role(region) == egui::accesskit::Role::GenericContainer {
                continue;
            }
            let named = shown.composition.text.iter().find(|entry| region.path.strip_prefix(entry.path.as_str()).is_some_and(|rest| rest.starts_with('/'))).and_then(|entry| entry.value.as_deref()).map(|words| scene_marks::spoken(words).into_owned());
            nodes.push(access::Node { key: region_key(region), parent: None, role: role(region), actionable: actionable(region), name: named.unwrap_or_else(|| region_name(region, &said)), value: region_value(region), bounds: rect });
        }
        for (at, entry) in shown.composition.text.iter().enumerate() {
            let bounds = shown.composition.regions.iter().find(|region| region.path == entry.path).map_or(body, |region| place(region.rect));
            let value = match (&entry.value, &entry.missing) {
                (Some(value), _) => Some(scene_marks::spoken(value).into_owned()),
                (None, Some(_)) => Some(app_base::missing::BLANK_VALUE.to_owned()),
                (None, None) => None,
            };
            nodes.push(access::Node { key: Key::of(("game text", at)), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: entry.label.clone(), value, bounds });
        }
        let hovered = held.hover.or(match held.focus {
            Some(Hit::Region(at)) => Some(at),
            _ => None,
        });
        anchor = hovered.and_then(|at| held.regions().get(at)).and_then(|region| tooltip_line(region).map(|tip| (tip, place(region.rect))));
    }
    f.set_clip(scene_marks::ClipId::WIDGET);

    if shown.is_none() || held.own_close() {
        let side = chrome.icon_button_size;
        let close = Rect::new(w - pad - side, pad, w - pad, pad + side);
        crate::plate::plate(&mut f, key(Hit::Close).child("plate"), close, tokens, tokens.radius.get(chrome.chip_radius), scene_style::FloatingSurface::Popup, false);
        nodes.push(controls::icon_button(&mut f, &kit, &controls::IconButton { key: key(Hit::Close), rect: close, icon: Icon::Close, name: &format!("Close {said}"), enabled: true, focused: held.ring(Hit::Close) }));
        hits.push((close, Hit::Close));
    }
    if let Some((tip, region)) = anchor {
        nodes.push(tooltip(&mut f, &tip, region, body, tokens, text));
    }
    (b.finish(), f.finish(), Laid { hits, nodes, controls: Vec::new(), body })
}

pub(crate) fn tooltip(f: &mut SceneBuilder, label: &str, anchor: Rect, room: Rect, tokens: &Tokens, text: &dyn TextMeasure) -> access::Node {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let key = Key::of("game tooltip");
    let inset = tokens.space.get(SpaceRole::Sm);
    let widest = c.tooltip_max_width.min(room.width() - twice(inset + c.tooltip_pad_x)).max(0.0);
    let style = tokens.type_scale.get(c.tooltip_font);
    let mut lines = Vec::new();
    for paragraph in label.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if !line.is_empty() && text.width(&longer, &style) > widest {
                lines.push(text.shape(&std::mem::take(&mut line), &style, Some(widest)));
                line = word.to_owned();
            } else {
                line = longer;
            }
        }
        lines.push(text.shape(&line, &style, Some(widest)));
    }
    let line_height = lines.first().map_or(0.0, |line| line.ascent + line.descent);
    let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
    let (w, h) = (width + twice(c.tooltip_pad_x), line_height * lines.len() as f32 + twice(c.tooltip_pad_y));
    let x = (anchor.x0 + half(anchor.width() - w)).clamp(room.x0 + inset, (room.x1 - inset - w).max(room.x0 + inset));
    let below = anchor.y1 + c.tooltip_offset;
    let y = if below + h <= room.y1 - inset { below } else { (anchor.y0 - c.tooltip_offset - h).max(room.y0 + inset) };
    let rect = Rect::new(x, y, x + w, y + h);
    crate::plate::plate(f, key.child("plate"), rect, tokens, tokens.radius.get(c.tooltip_radius), scene_style::FloatingSurface::Hover, true);
    for (at, line) in lines.iter().enumerate() {
        f.text(key.child(("line", at)), Point::new(rect.x0 + c.tooltip_pad_x, rect.y0 + c.tooltip_pad_y + line_height * at as f32 + line.ascent), line, tokens.colour(c.overlay_ink).into());
    }
    access::Node { key, parent: None, role: egui::accesskit::Role::Tooltip, actionable: false, name: scene_marks::spoken(label).into_owned(), value: None, bounds: rect }
}
