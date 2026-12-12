use app_base::access::Node;
use app_details::details::production::{CLOSE, HEADER, Hit, Kind, Laid, Load, Paint, format_produced_amount, key, missing_text, resolved_title, wrap_lines};
use app_details::missing::{BUSY, DASH, NOT_RECORDED};
use game_model::production_detail::{
    FACTORS, MEASURES, ProducedCount, ProducedDetailView, ProducedMeasure, ProductionLineBreakdown, evaluate_line_breakdown, evaluate_produced, format_fixed5_exact, sort_produced_models,
};
use scene_marks::{ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};

use crate::parts::half;

#[expect(clippy::too_many_arguments, reason = "draws one selectable chip with focus ring, hit rect and accessibility node")]
fn draw_chip(
    b: &mut SceneBuilder,
    rect: Rect,
    label: &str,
    spoken: &str,
    hit: Hit,
    selected: bool,
    focused: bool,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<Node>,
    focus_order: &mut Vec<Hit>,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let radius = tokens.radius.get(chrome.chip_radius);
    let fill = ink(if selected { ColourRole::FillControlSelected } else { ColourRole::FillControl });
    let line = if selected { ColourRole::Accent } else { ColourRole::Hairline };
    b.rect(Key::of(("prod chip bg", key(hit).0)), rect, &RectStyle::fill(fill).radius(radius).stroke(chrome.control_stroke, ink(line)));
    if focused {
        chrome_controls::scene::ring(b, &chrome_controls::scene::Paint { c: chrome, tokens, scale: 1.0, opacity: 1.0 }, Key::of(("prod chip focus", key(hit).0)), rect, radius, false);
    }
    let font = tokens.type_scale.get(chrome.tab_font);
    let shaped = text.shape(label, &font, Some((rect.width() - chrome.tab_pad_x).max(0.0)));
    let text_ink = ink(if selected { ColourRole::TextPrimary } else { ColourRole::TextSecondary });
    let x = rect.x0 + half(rect.width() - shaped.width);
    b.text(key(hit), Point::new(x, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, text_ink);
    hits.push((rect, hit));
    focus_order.push(hit);
    nodes.push(Node {
        key: key(hit),
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: true,
        name: spoken.to_owned(),
        value: Some(if selected { "Selected".to_owned() } else { "Unselected".to_owned() }),
        bounds: rect,
    });
}

pub fn lay(held: &Paint<'_>, size: (f32, f32), ppp: f32, tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure) -> Laid {
    let chrome = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let panel_radius = tokens.radius.get(chrome.overlay_radius);
    let title = resolved_title(held.title, held.kind);

    let mut b = SceneBuilder::new();
    let frame = Rect::new(0.0, 0.0, w, h);
    b.rect(Key::of("prod panel"), frame, &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(panel_radius).stroke(chrome.control_stroke.max(1.0), ink(ColourRole::HairlineStrong)));
    b.rect(Key::of("prod header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(panel_radius));

    let close = Rect::new(w - header, 0.0, w, header);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let shaped_title = text.shape(&title, &title_style, Some((close.x0 - pad - pad).max(0.0)));
    b.text(key(Hit::Title), Point::new(pad, widget_core::ctx::baseline(0.0, header, &shaped_title)), &shaped_title, ink(ColourRole::TextPrimary));

    if held.focus == Some(Hit::Close) {
        b.rect(Key::of("prod close focus"), close, &RectStyle::fill(ink(ColourRole::FillControlHover)));
        chrome_controls::scene::ring(&mut b, &chrome_controls::scene::Paint { c: chrome, tokens, scale: 1.0, opacity: 1.0 }, Key::of("prod close focus"), close, 0.0, true);
    }
    let cross = text.shape("×", &title_style, None);
    b.text(key(Hit::Close), Point::new(close.x0 + half(close.width() - cross.width), widget_core::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));

    let date_text = widget_data::date::format_date_time(held.hour);
    let mut hits = vec![(close, Hit::Close), (Rect::new(0.0, 0.0, close.x0, header), Hit::Title)];
    let mut focus_order = vec![Hit::Close];
    let mut nodes = vec![
        Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title, value: Some(date_text.clone()), bounds: Rect::new(0.0, 0.0, close.x0, header) },
        Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close },
    ];

    let mut top = header + gap;
    let label_style = tokens.type_scale.get(TypeRole::Label);
    let meta_h = chrome.tab_height;
    let meta_line = match held.kind {
        Kind::Produced { measure, from_hour, .. } => {
            let period = match (*measure, from_hour) {
                (ProducedMeasure::Total, Some(start)) => format!("From {}", widget_data::date::format_date_time(*start)),
                _ => MEASURES.iter().find(|(m, _, _)| m == measure).map_or("Since Recording Start", |(_, full, _)| *full).to_owned(),
            };
            format!("{date_text} · {period}")
        }
        Kind::Line { state, .. } => match state {
            Load::Ready { data, .. } => match &data.organisation {
                Some(org) => format!("{date_text} · {} · Line #{} · {org}", data.country_tag, data.handle),
                None => format!("{date_text} · {} · Line #{}", data.country_tag, data.handle),
            },
            _ => date_text.clone(),
        },
    };
    let shaped_meta = text.shape(&meta_line, &label_style, Some((w - pad - pad).max(0.0)));
    b.text(Key::of("prod meta"), Point::new(pad, widget_core::ctx::baseline(top, meta_h, &shaped_meta)), &shaped_meta, ink(ColourRole::TextSecondary));
    top += meta_h + gap;

    let tab_font = tokens.type_scale.get(chrome.tab_font);
    let chip_h = chrome.tab_height;
    let chip_gap = tokens.space.get(SpaceRole::Xs);
    match held.kind {
        Kind::Produced { count, measure, refits, .. } => {
            let mut x = pad;
            for (choice, label) in [(ProducedCount::Ic, "Factory IC"), (ProducedCount::Units, "Units")] {
                let cw = text.width(label, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
                let rect = Rect::new(x, top, (x + cw).min(w - pad), top + chip_h);
                let hit = Hit::Count(choice);
                draw_chip(&mut b, rect, label, label, hit, *count == choice, held.focus == Some(hit), tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order);
                x = rect.x1 + chip_gap;
            }
            let refit_label = if *refits { "Refits: On" } else { "Refits: Off" };
            let rw = text.width(refit_label, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
            let refit_rect = Rect::new((w - pad - rw).max(x + chip_gap), top, w - pad, top + chip_h);
            draw_chip(
                &mut b,
                refit_rect,
                refit_label,
                "Include Refit Output",
                Hit::ToggleRefits,
                *refits,
                held.focus == Some(Hit::ToggleRefits),
                tokens,
                chrome,
                text,
                &mut hits,
                &mut nodes,
                &mut focus_order,
            );
            top += chip_h + chip_gap;

            let mut mx = pad;
            for &(m, full, short) in MEASURES {
                let mw = text.width(short, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
                let rect = Rect::new(mx, top, (mx + mw).min(w - pad), top + chip_h);
                let hit = Hit::Measure(m);
                draw_chip(&mut b, rect, short, full, hit, *measure == m, held.focus == Some(hit), tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order);
                mx = rect.x1 + chip_gap;
            }
            top += chip_h + gap;
        }
        Kind::Line { factor, .. } => {
            let mut cx = pad;
            let right = w - pad;
            for (idx, &(_, full, short)) in FACTORS.iter().enumerate() {
                let cw = text.width(short, &tab_font) + chrome.tab_pad_x + chrome.tab_pad_x;
                if cx > pad && cx + cw > right {
                    cx = pad;
                    top += chip_h + chip_gap;
                }
                let rect = Rect::new(cx, top, (cx + cw).min(right), top + chip_h);
                let hit = Hit::Factor(idx);
                draw_chip(&mut b, rect, short, full, hit, *factor == idx, held.focus == Some(hit), tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order);
                cx = rect.x1 + chip_gap;
            }
            top += chip_h + gap;
        }
    }

    b.rect(Key::of("prod controls divider"), Rect::new(pad, top, w - pad, top + chrome.control_stroke.max(1.0)), &RectStyle::fill(ink(ColourRole::Hairline)));
    top += gap;

    let body = Rect::new(0.0, top, w, (h - pad).max(top));
    hits.push((body, Hit::Body));
    let clip = b.clip(body);
    b.set_clip(clip);

    let (content, rows) = match held.kind {
        Kind::Produced { count, measure, refits, from_hour, state } => match state {
            Load::Loading { .. } => lay_message(&mut b, body, held.scroll, BUSY, ColourRole::TextSecondary, tokens, chrome, text, &mut nodes),
            Load::Error { missing, .. } => lay_message(&mut b, body, held.scroll, &missing_text(missing), ColourRole::Missing, tokens, chrome, text, &mut nodes),
            Load::Ready { data, .. } => match &data.now {
                None => lay_message(&mut b, body, held.scroll, NOT_RECORDED, ColourRole::Missing, tokens, chrome, text, &mut nodes),
                Some(snap) => {
                    let mut view = evaluate_produced(snap, data.before.as_ref(), *measure, *refits, *from_hour);
                    sort_produced_models(&mut view.models, *count);
                    lay_produced_body(&mut b, body, held.scroll, &view, *count, &date_text, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order)
                }
            },
        },
        Kind::Line { factor, state } => match state {
            Load::Loading { .. } => lay_message(&mut b, body, held.scroll, BUSY, ColourRole::TextSecondary, tokens, chrome, text, &mut nodes),
            Load::Error { missing, .. } => lay_message(&mut b, body, held.scroll, &missing_text(missing), ColourRole::Missing, tokens, chrome, text, &mut nodes),
            Load::Ready { data, .. } => {
                let factor_id = FACTORS.get(*factor).map_or("efficiency", |(id, _, _)| *id);
                let reply = evaluate_line_breakdown(data, factor_id);
                lay_line_body(&mut b, body, held.scroll, &reply, held.focus, tokens, chrome, text, &mut hits, &mut nodes, &mut focus_order)
            }
        },
    };

    b.set_clip(ClipId::WIDGET);
    Laid { build: b.finish(), hits, nodes, focus_order, body, content, rows }
}

#[expect(clippy::too_many_arguments, reason = "shared body state painter for loading, gap and missing states")]
fn lay_message(b: &mut SceneBuilder, body: Rect, scroll: f32, message: &str, tone: ColourRole, tokens: &Tokens, chrome: &ChromeStyle, text: &dyn TextMeasure, nodes: &mut Vec<Node>) -> (f32, usize) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let style = tokens.type_scale.get(TypeRole::Body);
    let line_h = chrome.row_height;
    let lines = wrap_lines(message, &style, (body.width() - pad - pad).max(0.0), text);
    let mut y = body.y0 + pad - scroll;
    for (idx, line) in lines.iter().enumerate() {
        let shaped = text.shape(line, &style, Some((body.width() - pad - pad).max(0.0)));
        if y + line_h > body.y0 && y < body.y1 {
            b.text(Key::of(("prod msg", idx)), Point::new(pad, widget_core::ctx::baseline(y, line_h, &shaped)), &shaped, ink(tone));
        }
        y += line_h;
    }
    nodes.push(Node {
        key: Key::of("prod message"),
        parent: None,
        role: egui::accesskit::Role::Label,
        actionable: false,
        name: message.to_owned(),
        value: None,
        bounds: Rect::new(pad, body.y0 + pad - scroll, body.width() - pad, y),
    });
    y += pad;
    ((y - (body.y0 - scroll)).max(0.0), 0)
}

#[expect(clippy::too_many_arguments, reason = "renders window #12 produced-models rows with viewport culling and exact amounts")]
fn lay_produced_body(
    b: &mut SceneBuilder,
    body: Rect,
    scroll: f32,
    view: &ProducedDetailView,
    count: ProducedCount,
    date_text: &str,
    focused: Option<Hit>,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<Node>,
    focus_order: &mut Vec<Hit>,
) -> (f32, usize) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let w = body.width();
    let row_h = chrome.row_height;
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let strong_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);
    let quiet_style = tokens.type_scale.get(TypeRole::Label);

    let total_amount = match count {
        ProducedCount::Ic => view.ic_total,
        ProducedCount::Units => view.units_total,
    };
    if !view.recorded || (view.models.is_empty() && total_amount.value.is_none()) {
        return lay_message(b, body, scroll, NOT_RECORDED, ColourRole::Missing, tokens, chrome, text, nodes);
    }

    let mut y = body.y0 - scroll;

    if view.partial_interval {
        let notice = match view.observation {
            Some(obs) => format!("Partial window: observation began at {}.", widget_data::date::format_date_time(obs)),
            None => "Partial window: observation began inside this period.".to_owned(),
        };
        let lines = wrap_lines(&notice, &quiet_style, (w - pad - pad).max(0.0), text);
        let box_h = lines.len() as f32 * chrome.tab_height + gap;
        if y + box_h > body.y0 && y < body.y1 {
            let mut ly = y + half(gap);
            for (idx, line) in lines.iter().enumerate() {
                let shaped = text.shape(line, &quiet_style, Some((w - pad - pad).max(0.0)));
                b.text(Key::of(("prod partial", idx)), Point::new(pad, widget_core::ctx::baseline(ly, chrome.tab_height, &shaped)), &shaped, ink(ColourRole::TextWarning));
                ly += chrome.tab_height;
            }
        }
        y += box_h;
    }

    let (total_text, _, total_missing) = format_produced_amount(total_amount, count);
    let total_h = row_h;
    if y + total_h > body.y0 && y < body.y1 {
        let shaped_val = text.shape(&total_text, &fig_style, None);
        let val_ink = ink(if total_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
        b.text(Key::of("prod total val"), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
        let shaped_lbl = text.shape("Total", &strong_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
        b.text(Key::of("prod total lbl"), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
        b.rect(Key::of("prod total div"), Rect::new(pad, y + total_h - chrome.control_stroke.max(1.0), w - pad, y + total_h), &RectStyle::fill(ink(ColourRole::Hairline)));
    }
    nodes.push(Node {
        key: Key::of("prod total"),
        parent: None,
        role: egui::accesskit::Role::ListItem,
        actionable: false,
        name: "Total".to_owned(),
        value: Some(total_text),
        bounds: Rect::new(0.0, y, w, y + total_h),
    });
    y += total_h;

    if view.models.is_empty() && !total_amount.at_least() {
        let empty = format!("Nothing delivered at {date_text}.");
        let shaped = text.shape(&empty, &body_style, Some((w - pad - pad).max(0.0)));
        if y + row_h > body.y0 && y < body.y1 {
            b.text(Key::of("prod empty"), Point::new(pad, widget_core::ctx::baseline(y + gap, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
        }
        nodes.push(Node {
            key: Key::of("prod empty node"),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: empty,
            value: None,
            bounds: Rect::new(pad, y + gap, w - pad, y + gap + row_h),
        });
        y += gap + row_h + pad;
        return ((y - (body.y0 - scroll)).max(0.0), 0);
    }

    for (idx, model) in view.models.iter().enumerate() {
        let amount = match count {
            ProducedCount::Ic => model.ic,
            ProducedCount::Units => model.units,
        };
        let (val_text, _, val_missing) = format_produced_amount(amount, count);
        let design_name = model.name.as_deref().unwrap_or(DASH);
        let type_suffix = match (model.type_recorded, model.type_name.as_deref()) {
            (true, Some(t)) => format!(" · {t}"),
            _ => format!(" · {DASH}"),
        };
        let full_label = format!("{design_name}{type_suffix}");
        let rh = row_h;
        let rect = Rect::new(0.0, y, w, y + rh);

        if rect.y1 > body.y0 && rect.y0 < body.y1 {
            let shaped_val = text.shape(&val_text, &fig_style, None);
            let val_ink = ink(if val_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
            b.text(Key::of(("prod row val", idx)), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
            let lbl_ink = ink(if model.name.is_none() { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
            let shaped_lbl = text.shape(&full_label, &body_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
            b.text(key(Hit::Row(idx)), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, lbl_ink);
            if focused == Some(Hit::Row(idx)) {
                chrome_controls::scene::ring(b, &chrome_controls::scene::Paint { c: chrome, tokens, scale: 1.0, opacity: 1.0 }, Key::of(("prod row focus", idx)), rect, tokens.focus_ring.row_radius, true);
            }
            hits.push((rect, Hit::Row(idx)));
        }
        focus_order.push(Hit::Row(idx));
        nodes.push(Node {
            key: key(Hit::Row(idx)),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: full_label,
            value: Some(val_text),
            bounds: rect,
        });
        y += rh;
    }

    y += pad;
    ((y - (body.y0 - scroll)).max(0.0), view.models.len())
}

#[expect(clippy::too_many_arguments, reason = "renders window #13 line-breakdown group, parts, residuals, note and warnings")]
fn lay_line_body(
    b: &mut SceneBuilder,
    body: Rect,
    scroll: f32,
    reply: &ProductionLineBreakdown,
    focused: Option<Hit>,
    tokens: &Tokens,
    chrome: &ChromeStyle,
    text: &dyn TextMeasure,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<Node>,
    focus_order: &mut Vec<Hit>,
) -> (f32, usize) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let w = body.width();
    let row_h = chrome.row_height;
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let strong_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);
    let quiet_style = tokens.type_scale.get(TypeRole::Label);

    let mut y = body.y0 - scroll;
    let mut row_count = 0_usize;

    match (&reply.group, &reply.missing) {
        (Some(group), _) => {
            let (total_text, total_missing) = match group.total_raw {
                Some(raw) => (format_fixed5_exact(i128::from(raw), group.decimals, &group.unit), false),
                None => (DASH.to_owned(), true),
            };
            if y + row_h > body.y0 && y < body.y1 {
                let shaped_val = text.shape(&total_text, &fig_style, None);
                let val_ink = ink(if total_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary });
                b.text(Key::of("line total val"), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
                let shaped_lbl = text.shape(&group.label, &strong_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
                b.text(Key::of("line total lbl"), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
                b.rect(Key::of("line total div"), Rect::new(pad, y + row_h - chrome.control_stroke.max(1.0), w - pad, y + row_h), &RectStyle::fill(ink(ColourRole::Hairline)));
            }
            nodes.push(Node {
                key: Key::of("line group total"),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: group.label.clone(),
                value: Some(total_text),
                bounds: Rect::new(0.0, y, w, y + row_h),
            });
            y += row_h;

            for (idx, part) in group.parts.iter().enumerate() {
                let is_other = part.label.is_none();
                let label = part.label.as_deref().unwrap_or("Other / not identified");
                let raw_fmt = format_fixed5_exact(part.raw, group.decimals, &group.unit);
                let val_text = if idx > 0 && part.raw > 0 { format!("+{raw_fmt}") } else { raw_fmt };
                let rh = row_h;
                let rect = Rect::new(0.0, y, w, y + rh);

                if rect.y1 > body.y0 && rect.y0 < body.y1 {
                    let shaped_val = text.shape(&val_text, &fig_style, None);
                    let val_ink = ink(if is_other { ColourRole::TextSecondary } else { ColourRole::TextPrimary });
                    b.text(Key::of(("line part val", idx)), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, val_ink);
                    let lbl_ink = ink(if is_other { ColourRole::TextSecondary } else { ColourRole::TextPrimary });
                    let shaped_lbl = text.shape(label, &body_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
                    b.text(key(Hit::Row(idx)), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, lbl_ink);
                    if focused == Some(Hit::Row(idx)) {
                        chrome_controls::scene::ring(b, &chrome_controls::scene::Paint { c: chrome, tokens, scale: 1.0, opacity: 1.0 }, Key::of(("line part focus", idx)), rect, tokens.focus_ring.row_radius, true);
                    }
                    hits.push((rect, Hit::Row(idx)));
                }
                focus_order.push(Hit::Row(idx));
                nodes.push(Node {
                    key: key(Hit::Row(idx)),
                    parent: None,
                    role: egui::accesskit::Role::ListItem,
                    actionable: false,
                    name: label.to_owned(),
                    value: Some(val_text),
                    bounds: rect,
                });
                y += rh;
                row_count += 1;
            }

            if !group.note.is_empty() {
                y += gap;
                if y > body.y0 && y < body.y1 {
                    b.rect(Key::of("line note div"), Rect::new(pad, y, w - pad, y + chrome.control_stroke.max(1.0)), &RectStyle::fill(ink(ColourRole::Hairline)));
                }
                y += gap;
                let note_lines = wrap_lines(&group.note, &quiet_style, (w - pad - pad).max(0.0), text);
                for (li, line) in note_lines.iter().enumerate() {
                    if y + chrome.tab_height > body.y0 && y < body.y1 {
                        let shaped = text.shape(line, &quiet_style, Some((w - pad - pad).max(0.0)));
                        b.text(Key::of(("line note", li)), Point::new(pad, widget_core::ctx::baseline(y, chrome.tab_height, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                    }
                    y += chrome.tab_height;
                }
            }
        }
        (None, Some(_)) => {
            let factor_title = FACTORS.iter().find(|(id, _, _)| *id == reply.selected).map_or(reply.selected.as_str(), |(_, full, _)| *full);
            if y + row_h > body.y0 && y < body.y1 {
                let shaped_val = text.shape(DASH, &fig_style, None);
                b.text(Key::of("line miss val"), Point::new(w - pad - shaped_val.width, widget_core::ctx::baseline(y, row_h, &shaped_val)), &shaped_val, ink(ColourRole::Missing));
                let shaped_lbl = text.shape(factor_title, &strong_style, Some((w - pad - pad - pad - shaped_val.width).max(0.0)));
                b.text(Key::of("line miss lbl"), Point::new(pad, widget_core::ctx::baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
            }
            nodes.push(Node {
                key: Key::of("line missing"),
                parent: None,
                role: egui::accesskit::Role::Label,
                actionable: false,
                name: factor_title.to_owned(),
                value: Some(DASH.to_owned()),
                bounds: Rect::new(0.0, y, w, y + row_h),
            });
            y += row_h;
        }
        (None, None) => return lay_message(b, body, scroll, NOT_RECORDED, ColourRole::Missing, tokens, chrome, text, nodes),
    }

    y += pad;
    ((y - (body.y0 - scroll)).max(0.0), row_count)
}
