use app_details::details::naval_battle::{BATTLE_NOT_AVAILABLE, DetailsLaid, READING_SINKING, SINKING_HEADING, SinkingState, TRY_AGAIN};
use app_details::missing::DASH;
use scene_marks::{ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, SpaceRole, Tokens, TypeRole, TypeStyle};

use crate::parts::half;

#[expect(clippy::too_many_arguments, reason = "draws a single Try again button with styled label and accessibility node")]
fn draw_retry_button(
    b: &mut SceneBuilder,
    x: f32,
    y: f32,
    c: &ChromeStyle,
    pad: f32,
    strong_style: &TypeStyle,
    tokens: &Tokens,
    text: &dyn TextMeasure,
    nodes: &mut Vec<app_base::access::Node>,
) -> Rect {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let btn = Rect::new(x, y, x + c.battle_retry_width, y + c.battle_retry_height);
    b.rect(
        Key::of("naval details retry fill"),
        btn,
        &RectStyle::fill(ink(ColourRole::FillControlHover)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::HairlineStrong)),
    );
    let lbl = text.shape(TRY_AGAIN, strong_style, None);
    b.text(
        Key::of("naval details retry"),
        Point::new(btn.x0 + half(btn.width() - lbl.width), widget_data::ctx::baseline(btn.y0, btn.height(), &lbl)),
        &lbl,
        ink(ColourRole::TextPrimary),
    );
    nodes.push(app_base::access::Node {
        key: app_details::details::battle::key(app_details::details::battle::Hit::Retry),
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: true,
        name: TRY_AGAIN.to_owned(),
        value: None,
        bounds: btn,
    });
    btn
}

pub fn lay(
    b: &mut SceneBuilder,
    body: Rect,
    sinking: &SinkingState,
    scroll: f32,
    resolve_country: &dyn Fn(u32) -> Option<String>,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) -> DetailsLaid {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let strong_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let label_style = tokens.type_scale.get(TypeRole::Label);

    let mut nodes = Vec::new();
    let clip = b.clip(body);
    b.set_clip(clip);

    let inner_x = body.x0 + pad;
    let inner_w = (body.width() - pad - pad).max(0.0);

    let (summary, reason, retryable) = match sinking {
        SinkingState::Unlinked { summary, reason, retryable } => (summary.as_deref(), reason.as_str(), *retryable),
        SinkingState::Loading => {
            let shaped = text.shape(READING_SINKING, &body_style, Some(inner_w));
            b.text(
                Key::of("sinking loading"),
                Point::new(body.x0 + half(body.width() - shaped.width), widget_data::ctx::baseline(body.y0, body.height(), &shaped)),
                &shaped,
                ink(ColourRole::TextSecondary),
            );
            nodes.push(app_base::access::Node {
                key: Key::of("sinking loading"),
                parent: None,
                role: egui::accesskit::Role::Status,
                actionable: false,
                name: READING_SINKING.to_owned(),
                value: None,
                bounds: body,
            });
            b.set_clip(ClipId::WIDGET);
            return DetailsLaid { content_height: 0.0, retry_rect: None, nodes };
        }
        _ => {
            b.set_clip(ClipId::WIDGET);
            return DetailsLaid { content_height: 0.0, retry_rect: None, nodes };
        }
    };

    let mut y = body.y0 + pad - scroll;
    let start_y = y;
    let row_h = c.battle_detail_row_height;

    let banner_h = row_h + row_h + if retryable { c.battle_retry_height + gap } else { 0.0 } + pad + pad;
    let banner = Rect::new(inner_x, y, inner_x + inner_w, y + banner_h);
    if banner.y1 > body.y0 && banner.y0 < body.y1 {
        b.rect(
            Key::of("sinking unlinked banner"),
            banner,
            &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::HairlineStrong)),
        );
        let head = text.shape(BATTLE_NOT_AVAILABLE, &strong_style, Some((inner_w - pad - pad).max(0.0)));
        b.text(
            Key::of("sinking unlinked title"),
            Point::new(inner_x + pad, widget_data::ctx::baseline(y + pad, row_h, &head)),
            &head,
            ink(ColourRole::TextPrimary),
        );
        if retryable {
            let why_shaped = text.shape(reason, &body_style, Some((inner_w - pad - pad).max(0.0)));
            b.text(
                Key::of("sinking unlinked reason"),
                Point::new(inner_x + pad, widget_data::ctx::baseline(y + pad + row_h, row_h, &why_shaped)),
                &why_shaped,
                ink(ColourRole::TextSecondary),
            );
        }
    }
    let retry_rect = if retryable {
        Some(draw_retry_button(b, inner_x + pad, y + pad + row_h + row_h + gap, c, pad, &strong_style, tokens, text, &mut nodes))
    } else {
        None
    };
    nodes.push(app_base::access::Node {
        key: Key::of("sinking unlinked access"),
        parent: None,
        role: egui::accesskit::Role::Status,
        actionable: false,
        name: BATTLE_NOT_AVAILABLE.to_owned(),
        value: retryable.then(|| reason.to_owned()),
        bounds: banner,
    });
    y += banner_h + c.battle_section_gap;

    if let Some(summary) = summary {
        let head = text.shape(SINKING_HEADING, &strong_style, None);
        if y + row_h > body.y0 && y < body.y1 {
            b.text(
                Key::of("sinking facts head"),
                Point::new(inner_x, widget_data::ctx::baseline(y, row_h, &head)),
                &head,
                ink(ColourRole::TextPrimary),
            );
        }
        y += row_h + gap;

        let country_of = |slot: Option<u32>| -> (String, bool) {
            match slot {
                Some(s) => (resolve_country(s).unwrap_or_else(|| format!("Slot {s}")), false),
                None => (DASH.to_owned(), true),
            }
        };
        let text_of = |val: &Option<String>| -> (String, bool) {
            match val {
                Some(v) => (v.clone(), false),
                None => (DASH.to_owned(), true),
            }
        };
        let (ship_v, ship_miss) = text_of(&summary.ship);
        let (cls_v, cls_miss) = text_of(&summary.class_name);
        let (zone_v, zone_miss) = text_of(&summary.sea_zone);
        let (cause_v, cause_miss) = text_of(&summary.cause);
        let (vic_v, vic_miss) = country_of(summary.victim_slot);
        let (kil_v, kil_miss) = country_of(summary.killer_slot);
        let rows = [
            ("Ship", ship_v, ship_miss),
            ("Class", cls_v, cls_miss),
            ("Date", widget_data::date::format_date_time(summary.sink_hour), false),
            ("Sea Zone", zone_v, zone_miss),
            ("Cause", cause_v, cause_miss),
            ("Victim", vic_v, vic_miss),
            ("Killer", kil_v, kil_miss),
        ];
        for (idx, (label, val, missing)) in rows.into_iter().enumerate() {
            let r = Rect::new(inner_x, y, inner_x + inner_w, y + row_h);
            if r.y1 > body.y0 && r.y0 < body.y1 {
                b.rect(
                    Key::of(("sinking fact bg", idx)),
                    r,
                    &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
                );
                let lbl = text.shape(label, &label_style, None);
                b.text(
                    Key::of(("sinking fact lbl", idx)),
                    Point::new(r.x0 + pad, widget_data::ctx::baseline(r.y0, row_h, &lbl)),
                    &lbl,
                    ink(ColourRole::TextSecondary),
                );
                let vx = r.x0 + c.battle_figure_width;
                let vs = text.shape(&val, &body_style, Some((r.x1 - vx - pad).max(0.0)));
                b.text(
                    Key::of(("sinking fact val", idx)),
                    Point::new(vx, widget_data::ctx::baseline(r.y0, row_h, &vs)),
                    &vs,
                    ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
                );
            }
            nodes.push(app_base::access::Node {
                key: Key::of(("sinking fact access", idx)),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: label.to_owned(),
                value: Some(val),
                bounds: r,
            });
            y += row_h + gap;
        }
    }

    let content_height = (y + pad - start_y).max(0.0);
    b.set_clip(ClipId::WIDGET);
    DetailsLaid { content_height, retry_rect, nodes }
}

