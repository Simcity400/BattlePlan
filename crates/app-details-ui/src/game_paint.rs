use app_base::access;
use crate::controls::{self, Face, Icon};
use app_details::details::game::{
    FOLLOW, FOLLOW_NAME, HEADER, Hit, Laid, Look, WINDOW, actionable, control, hour_text, key, panel_origin, region_key, region_name, region_value, role, tooltip_line,
};
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder};
use scene_style::{ColourRole, SpaceRole, TypeRole};

use crate::parts::{half, twice};

pub fn lay(look: &Look<'_>, size: (f32, f32)) -> (scene_marks::Build, scene_marks::Build, Laid) {
    let Look { title, held, ppp, tokens, styles, text } = *look;
    let pilled = widget_core::ctx::Measure::new(text, tokens);
    let text: &dyn scene_marks::TextMeasure = &pilled;
    let said = scene_marks::spoken(title);
    let chrome = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let mut b = SceneBuilder::new();
    let mut f = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let mut controls = Vec::new();
    let kit = controls::Look { tokens, styles, text };
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let label_style = tokens.type_scale.get(chrome.tooltip_font);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    crate::parts::panel(&mut b, Key::of("game panel"), Rect::new(0.0, 0.0, w, h), pad, chrome.control_stroke, tokens);
    b.rect(Key::of("game header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let close = Rect::new(w - header, 0.0, w, header);
    let follow = Rect::new(close.x0 - pad - chrome.game_follow_width, half(pad), close.x0 - pad, header - half(pad));
    let title_room = (follow.x0 - twice(pad)).max(0.0);
    let shaped = text.shape(title, &title_style, Some(title_room));
    b.text(key(Hit::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped)), &shaped, ink(ColourRole::TextPrimary));
    let dated = held.shown_hour().map(hour_text);
    nodes.push(access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: said.clone().into_owned(), value: dated, bounds: Rect::new(0.0, 0.0, title_room, header) });
    hits.push((Rect::new(0.0, 0.0, follow.x0, header), Hit::Title));
    let (node, follow_state) = controls::button(&mut b, &kit, &controls::Button { key: key(Hit::Follow), rect: follow, label: FOLLOW, name: FOLLOW_NAME, face: Face::Toggle { pressed: held.follow }, enabled: true, focused: held.ring(Hit::Follow) });
    hits.push((follow, Hit::Follow));
    nodes.push(node);
    controls.extend(follow_state);
    nodes.push(controls::icon_button(&mut b, &kit, &controls::IconButton { key: key(Hit::Close), rect: close, icon: Icon::Close, name: &format!("Close {said}"), enabled: true, focused: held.ring(Hit::Close) }));
    hits.push((close, Hit::Close));

    let notes_line = Rect::new(0.0, (h - chrome.game_notes_height).max(header), w, h);
    let body = Rect::new(0.0, header, w, notes_line.y0.max(header));
    let laid_body = body;
    let shown = held.shown.as_ref().filter(|_| held.failed.is_none());
    if shown.is_none() {
        b.rect(Key::of("game body"), body.inset(pad), &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half(pad)));
    }
    let note = held.note().map(str::to_owned);
    if let (Some(note), None) = (&note, shown) {
        let shaped = text.shape(note, &body_style, Some((body.width() - twice(pad)).max(0.0)));
        b.text(key(Hit::Body).child("note"), Point::new(body.x0 + half(body.width() - shaped.width), widget_core::ctx::baseline(body.y0, body.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    hits.push((body, Hit::Body));
    nodes.push(access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: WINDOW.to_owned(), value: note.filter(|_| shown.is_none()), bounds: body });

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
            nodes.push(access::Node { key: region_key(region), parent: None, role: role(region), actionable: actionable(region), name: region_name(region, &said), value: region_value(region), bounds: rect });
        }
        f.set_clip(scene_marks::ClipId::WIDGET);
        for (at, entry) in shown.composition.text.iter().enumerate() {
            let bounds = shown.composition.regions.iter().find(|region| region.path == entry.path).map_or(body, |region| place(region.rect));
            let value = match (&entry.value, &entry.missing) {
                (Some(value), _) => Some(scene_marks::spoken(value).into_owned()),
                (None, Some(_)) => Some(app_base::missing::DASH.to_owned()),
                (None, None) => None,
            };
            nodes.push(access::Node { key: Key::of(("game text", at)), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: entry.label.clone(), value, bounds });
        }
    }

    let hovered = held.hover.or(match held.focus {
        Some(Hit::Region(at)) => Some(at),
        _ => None,
    });
    let tip = shown.and(hovered).and_then(|at| held.regions().get(at)).and_then(tooltip_line);
    let line = match (&tip, shown) {
        (Some(tip), _) => tip.clone(),
        (None, Some(shown)) => hour_text(held.shown_hour().unwrap_or(shown.hour)),
        (None, None) => hour_text(held.hour()),
    };
    let shaped = text.shape(&line, &label_style, Some((w - twice(pad)).max(0.0)));
    b.text(key(Hit::Notes), Point::new(pad, widget_core::ctx::baseline(notes_line.y0, notes_line.height(), &shaped)), &shaped, ink(if tip.is_some() { ColourRole::TextPrimary } else { ColourRole::TextTertiary }));
    nodes.push(access::Node { key: key(Hit::Notes), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: scene_marks::spoken(&line).into_owned(), value: None, bounds: notes_line });
    hits.push((notes_line, Hit::Notes));
    (b.finish(), f.finish(), Laid { hits, nodes, controls, body: laid_body })
}
