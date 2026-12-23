use app_kit::access;
use crate::controls::{self, Icon};
use app_details::details::game::{Hit, Laid, Look, actionable, control, hour_text, key, panel_origin, region_key, region_name, region_value, role, spoken_tooltip};
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, ShapedText, TextMeasure};
use scene_style::{ColourRole, SpaceRole, Tokens, TypeRole};

use crate::parts::{half, twice};

pub(crate) const MISSING_TOOLTIP_ART: &str = "Tooltip art missing";

enum Tipped {
    Game(String, Rect),
    Missing(String, String, Rect),
}

pub fn lay(look: &Look<'_>, size: (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid) {
    let Look { title, held, tokens, styles, text } = *look;
    let pilled = widget_core::ctx::Measure::new(text, tokens);
    let text: &dyn scene_marks::TextMeasure = &pilled;
    let said = scene_marks::spoken(title);
    let chrome = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let placeholder = RectStyle::fill(ink(chrome.placeholder_band)).stroke(chrome.control_stroke, ink(chrome.quiet_ink));
    let (w, h) = size;
    let pad = tokens.space.get(SpaceRole::Sm);
    let mut b = SceneBuilder::new();
    let mut f = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let kit = controls::Look { tokens, styles, text };
    let label_style = tokens.type_scale.get(chrome.tooltip_font);
    let body = Rect::new(0.0, 0.0, w, h);
    let shown = held.picture().filter(|_| held.failed.is_none());
    if shown.is_none()
        && let Some(note) = held.unnamed().or(held.note())
    {
        b.rect(key(Hit::Body).child("placeholder"), body, &placeholder);
        let shaped = text.shape(note, &tokens.type_scale.get(TypeRole::Body), Some((w - twice(pad)).max(0.0)));
        b.text(key(Hit::Body).child("note"), Point::new(half(w - shaped.width), widget_core::ctx::baseline(0.0, h, &shaped)), &shaped, ink(chrome.quiet_ink));
    }
    hits.push((body, Hit::Body));
    let value = match shown {
        Some(_) if held.named() => held.refusal().or(held.note()).map(str::to_owned),
        Some(_) => held.shown_hour().map(hour_text),
        None => held.unnamed().or(held.note()).map(str::to_owned),
    };
    nodes.push(access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: said.clone().into_owned(), value, bounds: body });

    let own_close = held.own_close().then(|| Rect::from_size(w - pad - chrome.icon_button_size, pad, chrome.icon_button_size, chrome.icon_button_size));
    let mut tipped = None;
    if let Some(shown) = shown {
        let [ox, oy] = panel_origin(body, shown.composition.logical_size, shown.scale);
        let place = |[x, y, w, h]: [f32; 4]| Rect::new(ox + x * shown.scale, oy + y * shown.scale, ox + (x + w) * shown.scale, oy + (y + h) * shown.scale);
        let clip = f.clip(body);
        f.set_clip(clip);
        if let Some((index, copies)) = held.design_version() {
            let draft = held.view().draft;
            let edited = shown.composition.design_edited;
            let label = match (draft, index, edited) {
                (true, _, _) => "Custom · Draft".to_owned(),
                (false, 0, true) => "Unsaved edits".to_owned(),
                (false, 0, false) => "Recorded".to_owned(),
                (false, _, true) => format!("Custom {index} · Edited"),
                (false, _, false) => format!("Custom {index}"),
            };
            let navigate = copies > 0 && !draft;
            let side = chrome.icon_button_size.min(chrome.designer_button_size * shown.scale);
            let header = Rect::new(ox, oy, w, oy + chrome.designer_header_height * shown.scale);
            let first = nodes.len();
            let closes = shown.composition.regions.iter().filter(|region| region.close).map(|region| place(region.rect)).filter(|rect| rect.y0 < header.y1);
            let beside = closes.chain(own_close).min_by(|a, b| a.x0.total_cmp(&b.x0)).unwrap_or(Rect::new(w, header.y0, w, header.y1));
            let top = beside.y0 + half(beside.height() - side);
            let mut right = beside.x0 - twice(pad);
            if held.needs_design_button() {
                let label = if draft { "Reset" } else { "Duplicate" };
                let width = text.shape(label, &tokens.type_scale.get(chrome.button_font), None).width + twice(pad);
                let rect = Rect::from_size(right - width, top, width, side);
                let action = controls::Button { key: self::key(Hit::DesignButton), rect, label, name: label, face: controls::Face::Action, enabled: true, focused: held.ring(Hit::DesignButton) };
                nodes.push(controls::button(&mut f, &kit, &action).0);
                hits.push((rect, Hit::DesignButton));
                right = if navigate { rect.x0 } else { rect.x0 - pad };
            }
            if navigate {
                for (hit, icon, name) in [(Hit::NextDesign, Icon::ChevronRight, "Next design"), (Hit::PreviousDesign, Icon::ChevronLeft, "Previous design")] {
                    right -= side;
                    let bounds = Rect::from_size(right, top, side, side);
                    let key = self::key(hit);
                    controls::glyph(&mut f, &kit, key, bounds, icon, chrome.quiet_ink);
                    if held.ring(hit) {
                        controls::ring(&mut f, &kit, key.child("focus"), bounds);
                    }
                    nodes.push(access::Node { key, parent: None, role: egui::accesskit::Role::Button, actionable: true, name: name.to_owned(), value: None, bounds });
                    hits.push((bounds, hit));
                }
            }
            let shaped = text.shape(&label, &tokens.type_scale.get(TypeRole::Label), Some(w * chrome.designer_label_ratio));
            let rect = Rect::from_size(right - shaped.width, top, shaped.width, side);
            let colour = if draft || edited || index != 0 { ColourRole::AccentInk } else { chrome.quiet_ink };
            let key = key(Hit::Body).child("design origin");
            f.text(key, Point::new(rect.x0, widget_core::ctx::baseline(top, side, &shaped)), &shaped, ink(colour));
            nodes.push(access::Node { key, parent: None, role: egui::accesskit::Role::Label, actionable: false, name: label, value: None, bounds: rect });
            nodes[first..].reverse();
        }
        for (at, placeholder_art) in shown.composition.placeholders.iter().enumerate() {
            let rect = place(placeholder_art.rect);
            f.rect(Key::of(("game placeholder", at)), rect, &placeholder);
            let shaped = text.shape(&placeholder_art.label, &label_style, Some(rect.width().max(0.0)));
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
                (None, Some(_)) => Some(app_kit::missing::BLANK_VALUE.to_owned()),
                (None, None) => None,
            };
            nodes.push(access::Node { key: Key::of(("game text", at)), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: entry.label.clone(), value, bounds });
        }
        tipped = match held.tip() {
            Some((at, tip, [x, y])) => held.regions().get(at).and_then(spoken_tooltip).map(|line| Tipped::Game(line, place([x, y, tip.size[0] as f32, tip.size[1] as f32]))),
            None => held.tip_refused().and_then(|(at, why)| {
                let region = held.regions().get(at)?;
                Some(Tipped::Missing(spoken_tooltip(region)?, why, place(region.rect)))
            }),
        };
    }
    f.set_clip(scene_marks::ClipId::WIDGET);

    if let Some(close) = own_close {
        f.rect(key(Hit::Close).child("placeholder"), close, &placeholder);
        controls::glyph(&mut f, &kit, key(Hit::Close), close, Icon::Close, chrome.quiet_ink);
        if held.ring(Hit::Close) {
            controls::ring(&mut f, &kit, key(Hit::Close).child("focus"), close);
        }
        nodes.push(access::Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: format!("Close {said}"), value: None, bounds: close });
        hits.push((close, Hit::Close));
    }
    match tipped {
        Some(Tipped::Game(line, bounds)) => nodes.push(access::Node { key: Key::of("game tooltip"), parent: None, role: egui::accesskit::Role::Tooltip, actionable: false, name: scene_marks::spoken(&line).into_owned(), value: None, bounds }),
        Some(Tipped::Missing(line, why, region)) => nodes.push(missing_tooltip(&mut f, &line, &why, region, body, tokens, text)),
        None => {}
    }
    (b.finish(), f.finish(), Laid { hits, nodes, controls: Vec::new(), body })
}

fn missing_tooltip(f: &mut SceneBuilder, line: &str, why: &str, anchor: Rect, room: Rect, tokens: &Tokens, text: &dyn TextMeasure) -> access::Node {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let key = Key::of("game tooltip");
    let named = format!("{line}\n{MISSING_TOOLTIP_ART}: {why}");
    let (rect, lines, line_height) = block(&named, anchor, room, tokens, text);
    f.rect(key.child("placeholder"), rect, &RectStyle::fill(tokens.colour(c.placeholder_band).into()).stroke(c.control_stroke, tokens.colour(c.quiet_ink).into()));
    for (at, shaped) in lines.iter().enumerate() {
        f.text(key.child(("line", at)), Point::new(rect.x0 + c.tooltip_pad_x, rect.y0 + c.tooltip_pad_y + line_height * at as f32 + shaped.ascent), shaped, tokens.colour(c.quiet_ink).into());
    }
    access::Node { key, parent: None, role: egui::accesskit::Role::Tooltip, actionable: false, name: scene_marks::spoken(&named).into_owned(), value: None, bounds: rect }
}

pub(crate) fn tooltip(f: &mut SceneBuilder, label: &str, anchor: Rect, room: Rect, tokens: &Tokens, text: &dyn TextMeasure) -> access::Node {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let key = Key::of("game tooltip");
    let (rect, lines, line_height) = block(label, anchor, room, tokens, text);
    crate::plate::plate(f, key.child("plate"), rect, tokens, tokens.radius.get(c.tooltip_radius), scene_style::FloatingSurface::Hover, true);
    for (at, line) in lines.iter().enumerate() {
        f.text(key.child(("line", at)), Point::new(rect.x0 + c.tooltip_pad_x, rect.y0 + c.tooltip_pad_y + line_height * at as f32 + line.ascent), line, tokens.colour(c.overlay_ink).into());
    }
    access::Node { key, parent: None, role: egui::accesskit::Role::Tooltip, actionable: false, name: scene_marks::spoken(label).into_owned(), value: None, bounds: rect }
}

fn block(label: &str, anchor: Rect, room: Rect, tokens: &Tokens, text: &dyn TextMeasure) -> (Rect, Vec<ShapedText>, f32) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let inset = tokens.space.get(SpaceRole::Sm);
    let widest = c.tooltip_max_width.min(room.width() - twice(inset + c.tooltip_pad_x)).max(0.0);
    let style = tokens.type_scale.get(c.tooltip_font);
    let lines: Vec<ShapedText> = label
        .lines()
        .flat_map(|paragraph| wrap(paragraph, |line| text.width(line, &style) <= widest))
        .map(|line| text.shape(&line, &style, Some(widest)))
        .collect();
    let line_height = lines.first().map_or(0.0, |line| line.ascent + line.descent);
    let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
    let (w, h) = (width + twice(c.tooltip_pad_x), line_height * lines.len() as f32 + twice(c.tooltip_pad_y));
    let x = (anchor.x0 + half(anchor.width() - w)).clamp(room.x0 + inset, (room.x1 - inset - w).max(room.x0 + inset));
    let below = anchor.y1 + c.tooltip_offset;
    let y = if below + h <= room.y1 - inset { below } else { (anchor.y0 - c.tooltip_offset - h).max(room.y0 + inset) };
    (Rect::new(x, y, x + w, y + h), lines, line_height)
}

fn wrap(paragraph: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut space = None;
    for ch in paragraph.chars() {
        if ch.is_whitespace() {
            space = Some(line.len());
        }
        line.push(ch);
        while line.chars().nth(1).is_some() && !fits(line.trim_end()) {
            match space.take().filter(|at| *at > 0) {
                Some(at) => {
                    let rest = line.split_off(at);
                    lines.push(line.trim_end().to_owned());
                    line = rest.trim_start().to_owned();
                }
                None => {
                    let Some(last) = line.pop() else { break };
                    lines.push(std::mem::replace(&mut line, last.to_string()));
                }
            }
        }
    }
    lines.push(line);
    lines
}
