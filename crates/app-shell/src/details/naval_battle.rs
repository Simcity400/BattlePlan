use std::sync::Arc;

use app_state::details::Read;
use game_model::battle_link::{HourSpan, NavalBattleKey};
use game_model::land_battle::{
    FIXED5_DECIMALS, Figure, SideCountries, format_exact_fixed5, format_whole_fixed5,
};
use game_model::naval_battle::{
    CLASS_UNAVAILABLE, FLEETS_NOT_RECORDED, LOSSES_SO_FAR, NAMED_SHIPS_UNAVAILABLE, NO_FLEETS, NO_NAMED_SHIPS,
    NavalBattleDetail, NavalBattleStatus, NavalFleetSide, NavalResultAt, SHIP_NAME_UNAVAILABLE, SinkingSummary,
};
use scene_marks::{ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole, TypeStyle};
use widget_core::format::{LOADING_LABEL, NOT_RECORDED_LABEL};
use widget_core::tooltip::{TipRow, TipValue, Tone};
use widget_core::{Fixed, Format};

pub const DETAIL_UNREAD: &str = "The naval battle’s details couldn’t be read.";
pub const READING_DETAIL: &str = "Reading the naval battle’s details…";
pub const READING_SINKING: &str = "Reading the sinking and its battle…";
pub const BATTLE_NOT_AVAILABLE: &str = "Battle not available";
pub const TRY_AGAIN: &str = "Try again";
pub const ATTACKER_ROLE: &str = "Attacker";
pub const DEFENDER_ROLE: &str = "Defender";
pub const ATTACKING_FLEETS: &str = "Attacking fleets";
pub const DEFENDING_FLEETS: &str = "Defending fleets";
pub const NAMED_SHIPS_LOST: &str = "Named ships lost";
pub const SINKING_HEADING: &str = "Sinking";
pub const RESULT_LABEL: &str = "Result";
pub const AS_RECORDED_ON: &str = "As recorded on";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailState {
    Wanted,
    Loading,
    Ready(Arc<NavalBattleDetail>),
    Missing(String),
    Failed(String),
}

impl DetailState {
    pub fn detail(&self) -> Option<&NavalBattleDetail> {
        match self {
            Self::Ready(detail) => Some(detail),
            _ => None,
        }
    }

    pub fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::Wanted | Self::Loading => {}
            Self::Ready(detail) => {
                detail.key.hash(hasher);
                detail.reads.len().hash(hasher);
                detail.fleet_reads.len().hash(hasher);
                detail.named_ships.len().hash(hasher);
                detail.status.hash(hasher);
                detail.end_hour.hash(hasher);
                detail.place.hash(hasher);
                detail.ship_read.hash(hasher);
            }
            Self::Missing(why) | Self::Failed(why) => why.hash(hasher),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkingState {
    None,
    Loading,
    Unlinked {
        summary: Option<Arc<SinkingSummary>>,
        reason: String,
        retryable: bool,
    },
    Linked {
        summary: Arc<SinkingSummary>,
        key: NavalBattleKey,
    },
}

impl SinkingState {
    pub fn summary(&self) -> Option<&SinkingSummary> {
        match self {
            Self::Linked { summary, .. } => Some(summary),
            Self::Unlinked { summary, .. } => summary.as_deref(),
            Self::None | Self::Loading => None,
        }
    }

    pub fn is_unlinked(&self) -> bool {
        matches!(self, Self::Unlinked { .. })
    }

    pub fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::None | Self::Loading => {}
            Self::Unlinked { summary, reason, retryable } => {
                reason.hash(hasher);
                retryable.hash(hasher);
                if let Some(s) = summary {
                    s.sink_hour.hash(hasher);
                    s.ship.hash(hasher);
                    s.sea_zone.hash(hasher);
                }
            }
            Self::Linked { summary, key } => {
                key.hash(hasher);
                summary.sink_hour.hash(hasher);
                summary.ship.hash(hasher);
            }
        }
    }
}

pub struct DetailsLaid {
    pub content_height: f32,
    pub retry_rect: Option<Rect>,
    pub nodes: Vec<crate::access::Node>,
}

pub fn header_title(detail: Option<&NavalBattleDetail>, sinking: &SinkingState, fallback: &str) -> String {
    let place = detail.and_then(|d| d.place.as_deref()).filter(|s| !s.is_empty());
    let ship = sinking.summary().and_then(|s| s.ship.as_deref()).filter(|s| !s.is_empty());
    match (ship, place) {
        (Some(ship), Some(place)) => format!("{ship} · {place}"),
        (Some(ship), None) => ship.to_owned(),
        (None, Some(place)) => place.to_owned(),
        (None, None) => fallback.to_owned(),
    }
}

pub fn header_span(
    detail: Option<&NavalBattleDetail>,
    sinking: &SinkingState,
    as_of: i32,
    clock_span: Option<HourSpan>,
) -> Option<String> {
    if let Some(detail) = detail {
        let end = detail.gated_end_hour(as_of);
        if detail.status == NavalBattleStatus::Ongoing {
            return Some(widget_core::date::format_date_range(detail.start_hour, as_of));
        }
        if let Some(end_hour) = end {
            return Some(widget_core::date::format_date_range(detail.start_hour, end_hour));
        }
        return Some(widget_core::date::format_day(detail.start_hour));
    }
    if let Some(summary) = sinking.summary() {
        return Some(widget_core::date::format_date_time(summary.sink_hour));
    }
    clock_span.map(|span| widget_core::date::format_date_range(span.first, span.last))
}

fn format_int(value: i64) -> String {
    widget_core::format::format_shown(Fixed::integer(i128::from(value)), &Format::Integer).unwrap_or_else(|_| value.to_string())
}

fn format_u32(value: u32) -> String {
    format_int(i64::from(value))
}

fn format_ic_whole(raw: i64) -> String {
    match Fixed::from_i64(raw, FIXED5_DECIMALS) {
        Ok(fixed) => widget_core::format::format_shown(fixed, &Format::Integer).unwrap_or_else(|_| format_whole_fixed5(raw)),
        Err(_) => format_whole_fixed5(raw),
    }
}

fn half(v: f32) -> f32 {
    f32::midpoint(v, 0.0)
}

fn side_colours(tokens: &Tokens) -> [Color; 2] {
    let a = tokens.series.slot(0).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Accent).into());
    let d = tokens.series.slot(1).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Negative).into());
    [a, d]
}

fn countries_summary(countries: &SideCountries, resolve_country: &dyn Fn(u32) -> Option<String>) -> (String, Option<String>) {
    let mut names = Vec::with_capacity(countries.slots.len());
    for &slot in &countries.slots {
        match resolve_country(slot) {
            Some(name) if !name.is_empty() => names.push(name),
            _ => names.push(format!("Slot {slot}")),
        }
    }
    let suffix = match (&countries.missing_reason, names.is_empty()) {
        (Some(_), true) => Some("Countries not recorded"),
        (Some(_), false) => Some("Others not recorded"),
        (None, true) => Some("Countries not recorded"),
        (None, false) => None,
    };
    let line = match (names.is_empty(), suffix) {
        (true, Some(s)) => s.to_owned(),
        (false, Some(s)) => format!("{} · {s}", names.join(", ")),
        (false, None) => names.join(", "),
        (true, None) => String::new(),
    };
    (line, countries.missing_reason.clone())
}

fn figure_display<T: Copy>(
    label: &'static str,
    figure: &Figure<T>,
    fmt: fn(T) -> String,
    exact: Option<fn(T) -> String>,
) -> (&'static str, String, Option<String>, bool, bool) {
    match figure {
        Figure::Known { value, so_far } => {
            let shown = fmt(*value);
            let mut notes = Vec::new();
            if let Some(exact_fn) = exact {
                notes.push(format!("exact {}", exact_fn(*value)));
            }
            if *so_far {
                notes.push(LOSSES_SO_FAR.to_owned());
            }
            let detail = (!notes.is_empty()).then(|| notes.join("; "));
            (label, shown, detail, *so_far, false)
        }
        Figure::Missing(why) => (label, NOT_RECORDED_LABEL.to_owned(), Some(why.clone()), false, true),
    }
}

#[expect(clippy::too_many_arguments, reason = "draws both naval battle side cards keeping ships, convoys, losses and IC strictly separate")]
pub fn lay_sides(
    b: &mut SceneBuilder,
    rect: Rect,
    detail: &DetailState,
    local_hour: i32,
    as_of: i32,
    span: Option<HourSpan>,
    resolve_country: &dyn Fn(u32) -> Option<String>,
    tokens: &Tokens,
    text: &dyn TextMeasure,
    nodes: &mut Vec<crate::access::Node>,
) {
    let styles = FamilyStyles::at(tokens.scale);
    let c = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let role_style = tokens.type_scale.get(TypeRole::Label);
    let body_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let figure_style = tokens.type_scale.get(TypeRole::Figure);
    let quiet_style = tokens.type_scale.get(TypeRole::Label);
    let tint = side_colours(tokens);

    let col_w = half((rect.width() - pad - pad - gap).max(0.0));
    let roles = [ATTACKER_ROLE, DEFENDER_ROLE];

    let (countries, figures) = match detail {
        DetailState::Ready(data) => {
            let settled = data.settled(local_hour, span, as_of);
            let who = data.countries_at(local_hour, settled, as_of);
            let figs = data.figures_at(local_hour, settled, as_of);
            (Some(who), Some(figs))
        }
        _ => (None, None),
    };

    for side in 0..=1 {
        let x0 = if side == 0 { rect.x0 + pad } else { rect.x0 + pad + col_w + gap };
        let card = Rect::new(x0, rect.y0, x0 + col_w, rect.y1);
        b.rect(
            Key::of(("naval side card", side as u8)),
            card,
            &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
        );
        let bar = Rect::new(card.x0, card.y0, card.x0 + c.control_stroke + c.control_stroke, card.y1);
        b.rect(Key::of(("naval side tint", side as u8)), bar, &RectStyle::fill(tint[side]));

        let inner_x = card.x0 + pad;
        let inner_w = (card.width() - pad - pad).max(0.0);
        let top_h = c.battle_side_row_height;
        let role_shaped = text.shape(roles[side], &role_style, None);
        let role_x = (card.x1 - pad - role_shaped.width).max(inner_x);
        b.text(
            Key::of(("naval side role", side as u8)),
            Point::new(role_x, widget_core::ctx::baseline(card.y0 + gap, top_h, &role_shaped)),
            &role_shaped,
            ink(ColourRole::TextSecondary),
        );

        let who_room = (role_x - inner_x - gap).max(0.0);
        let (who_text, who_missing) = match &countries {
            Some(who) => countries_summary(&who[side], resolve_country),
            None => match detail {
                DetailState::Wanted | DetailState::Loading => (LOADING_LABEL.to_owned(), None),
                DetailState::Missing(why) | DetailState::Failed(why) => ("Countries not recorded".to_owned(), Some(why.clone())),
                DetailState::Ready(_) => unreachable!(),
            },
        };
        let who_shaped = text.shape(&who_text, &body_style, Some(who_room));
        let who_ink = if who_missing.is_some() { ColourRole::TextSecondary } else { ColourRole::TextPrimary };
        b.text(
            Key::of(("naval side who", side as u8)),
            Point::new(inner_x, widget_core::ctx::baseline(card.y0 + gap, top_h, &who_shaped)),
            &who_shaped,
            ink(who_ink),
        );

        let fig_y = card.y0 + gap + top_h + gap;
        let fig_h = (card.y1 - fig_y - gap).max(0.0);
        let items: [(&str, String, Option<String>, bool, bool); 5] = match &figures {
            Some(figs) => {
                let s = &figs[side];
                [
                    figure_display("Ships", &s.ships, format_u32, None),
                    figure_display("Convoys", &s.convoys, format_u32, None),
                    figure_display("Ships sunk", &s.ships_sunk, format_u32, None),
                    figure_display("Convoys sunk", &s.convoys_sunk, format_u32, None),
                    figure_display("IC lost", &s.ic_fixed5, format_ic_whole, Some(format_exact_fixed5)),
                ]
            }
            None => {
                let (shown, why, missing) = match detail {
                    DetailState::Wanted | DetailState::Loading => (LOADING_LABEL.to_owned(), None, true),
                    DetailState::Missing(why) | DetailState::Failed(why) => (NOT_RECORDED_LABEL.to_owned(), Some(why.clone()), true),
                    DetailState::Ready(_) => unreachable!(),
                };
                [
                    ("Ships", shown.clone(), why.clone(), false, missing),
                    ("Convoys", shown.clone(), why.clone(), false, missing),
                    ("Ships sunk", shown.clone(), why.clone(), false, missing),
                    ("Convoys sunk", shown.clone(), why.clone(), false, missing),
                    ("IC lost", shown, why, false, missing),
                ]
            }
        };
        let cell_w = inner_w / items.len() as f32;
        let mut summary_parts = Vec::with_capacity(items.len());
        for (col, (label, shown, reason, so_far, missing)) in items.into_iter().enumerate() {
            let fx = inner_x + cell_w * col as f32;
            let cell = Rect::new(fx, fig_y, fx + cell_w, fig_y + fig_h);
            let lbl = text.shape(label, &quiet_style, Some(cell_w));
            b.text(
                Key::of(("naval fig label", side as u8, col as u8)),
                Point::new(fx, widget_core::ctx::baseline(cell.y0, half(fig_h), &lbl)),
                &lbl,
                ink(ColourRole::TextSecondary),
            );
            let display = if so_far { format!("≥ {shown}") } else { shown.clone() };
            let val = text.shape(&display, &figure_style, Some(cell_w));
            let val_ink = if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary };
            b.text(
                Key::of(("naval fig value", side as u8, col as u8)),
                Point::new(fx, widget_core::ctx::baseline(cell.y0 + half(fig_h), half(fig_h), &val)),
                &val,
                ink(val_ink),
            );
            let spoken = match reason {
                Some(why) => format!("{label}: {display} ({why})"),
                None => format!("{label}: {display}"),
            };
            summary_parts.push(spoken);
        }

        let side_value = match who_missing {
            Some(why) => format!("{who_text} ({why}); {}", summary_parts.join("; ")),
            None => format!("{who_text}; {}", summary_parts.join("; ")),
        };
        nodes.push(crate::access::Node {
            key: Key::of(("naval side access", side as u8)),
            parent: None,
            role: egui::accesskit::Role::Group,
            actionable: false,
            name: roles[side].to_owned(),
            value: Some(side_value),
            bounds: card,
        });
    }
}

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
    nodes: &mut Vec<crate::access::Node>,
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
        Point::new(btn.x0 + half(btn.width() - lbl.width), widget_core::ctx::baseline(btn.y0, btn.height(), &lbl)),
        &lbl,
        ink(ColourRole::TextPrimary),
    );
    nodes.push(crate::access::Node {
        key: super::battle::key(super::battle::Hit::Retry),
        parent: None,
        role: egui::accesskit::Role::Button,
        actionable: true,
        name: TRY_AGAIN.to_owned(),
        value: None,
        bounds: btn,
    });
    btn
}

pub fn lay_unlinked_sinking(
    b: &mut SceneBuilder,
    body: Rect,
    sinking: &SinkingState,
    scroll: f32,
    resolve_country: &dyn Fn(u32) -> Option<String>,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) -> DetailsLaid {
    let styles = FamilyStyles::at(tokens.scale);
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
                Point::new(body.x0 + half(body.width() - shaped.width), widget_core::ctx::baseline(body.y0, body.height(), &shaped)),
                &shaped,
                ink(ColourRole::TextSecondary),
            );
            nodes.push(crate::access::Node {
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
            Point::new(inner_x + pad, widget_core::ctx::baseline(y + pad, row_h, &head)),
            &head,
            ink(ColourRole::TextPrimary),
        );
        let why_shaped = text.shape(reason, &body_style, Some((inner_w - pad - pad).max(0.0)));
        b.text(
            Key::of("sinking unlinked reason"),
            Point::new(inner_x + pad, widget_core::ctx::baseline(y + pad + row_h, row_h, &why_shaped)),
            &why_shaped,
            ink(ColourRole::TextSecondary),
        );
    }
    let retry_rect = if retryable {
        Some(draw_retry_button(b, inner_x + pad, y + pad + row_h + row_h + gap, c, pad, &strong_style, tokens, text, &mut nodes))
    } else {
        None
    };
    nodes.push(crate::access::Node {
        key: Key::of("sinking unlinked access"),
        parent: None,
        role: egui::accesskit::Role::Status,
        actionable: false,
        name: BATTLE_NOT_AVAILABLE.to_owned(),
        value: Some(reason.to_owned()),
        bounds: banner,
    });
    y += banner_h + c.battle_section_gap;

    if let Some(summary) = summary {
        let head = text.shape(SINKING_HEADING, &strong_style, None);
        if y + row_h > body.y0 && y < body.y1 {
            b.text(
                Key::of("sinking facts head"),
                Point::new(inner_x, widget_core::ctx::baseline(y, row_h, &head)),
                &head,
                ink(ColourRole::TextPrimary),
            );
        }
        y += row_h + gap;

        let country_of = |slot: Option<u32>, missing: &Option<String>| -> (String, Option<String>, bool) {
            match slot {
                Some(s) => (resolve_country(s).unwrap_or_else(|| format!("Slot {s}")), None, false),
                None => (NOT_RECORDED_LABEL.to_owned(), missing.clone(), true),
            }
        };
        let text_of = |val: &Option<String>, missing: &Option<String>| -> (String, Option<String>, bool) {
            match val {
                Some(v) => (v.clone(), missing.clone(), false),
                None => (NOT_RECORDED_LABEL.to_owned(), missing.clone(), true),
            }
        };
        let (ship_v, ship_m, ship_miss) = text_of(&summary.ship, &summary.ship_missing);
        let (cls_v, cls_m, cls_miss) = text_of(&summary.class_name, &summary.class_missing);
        let (zone_v, zone_m, zone_miss) = text_of(&summary.sea_zone, &summary.sea_zone_missing);
        let (cause_v, cause_m, cause_miss) = text_of(&summary.cause, &summary.cause_missing);
        let (vic_v, vic_m, vic_miss) = country_of(summary.victim_slot, &summary.victim_missing);
        let (kil_v, kil_m, kil_miss) = country_of(summary.killer_slot, &summary.killer_missing);
        let rows = [
            ("Ship", ship_v, ship_m, ship_miss),
            ("Class", cls_v, cls_m, cls_miss),
            ("Date", widget_core::date::format_date_time(summary.sink_hour), None, false),
            ("Sea zone", zone_v, zone_m, zone_miss),
            ("Cause", cause_v, cause_m, cause_miss),
            ("Victim", vic_v, vic_m, vic_miss),
            ("Killer", kil_v, kil_m, kil_miss),
        ];
        for (idx, (label, val, why, missing)) in rows.into_iter().enumerate() {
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
                    Point::new(r.x0 + pad, widget_core::ctx::baseline(r.y0, row_h, &lbl)),
                    &lbl,
                    ink(ColourRole::TextSecondary),
                );
                let vx = r.x0 + c.battle_figure_width;
                let shown = match &why {
                    Some(w) if missing => format!("{val} · {w}"),
                    _ => val.clone(),
                };
                let vs = text.shape(&shown, &body_style, Some((r.x1 - vx - pad).max(0.0)));
                b.text(
                    Key::of(("sinking fact val", idx)),
                    Point::new(vx, widget_core::ctx::baseline(r.y0, row_h, &vs)),
                    &vs,
                    ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
                );
            }
            nodes.push(crate::access::Node {
                key: Key::of(("sinking fact access", idx)),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: label.to_owned(),
                value: Some(match why {
                    Some(w) => format!("{val} ({w})"),
                    None => val,
                }),
                bounds: r,
            });
            y += row_h + gap;
        }
    }

    let content_height = (y + pad - start_y).max(0.0);
    b.set_clip(ClipId::WIDGET);
    DetailsLaid { content_height, retry_rect, nodes }
}

#[expect(clippy::too_many_arguments, reason = "lays out the scrollable naval battle Details tab: outcome, fleets per side, and named ships lost")]
pub fn lay_details(
    b: &mut SceneBuilder,
    body: Rect,
    detail: &DetailState,
    sinking: &SinkingState,
    local_hour: i32,
    as_of: i32,
    span: Option<HourSpan>,
    scroll: f32,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) -> DetailsLaid {
    let styles = FamilyStyles::at(tokens.scale);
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

    let data = match detail {
        DetailState::Ready(data) => data,
        DetailState::Wanted | DetailState::Loading => {
            let shaped = text.shape(READING_DETAIL, &body_style, Some(inner_w));
            b.text(
                Key::of("naval details loading"),
                Point::new(body.x0 + half(body.width() - shaped.width), widget_core::ctx::baseline(body.y0, body.height(), &shaped)),
                &shaped,
                ink(ColourRole::TextSecondary),
            );
            nodes.push(crate::access::Node {
                key: Key::of("naval details loading"),
                parent: None,
                role: egui::accesskit::Role::Status,
                actionable: false,
                name: READING_DETAIL.to_owned(),
                value: None,
                bounds: body,
            });
            b.set_clip(ClipId::WIDGET);
            return DetailsLaid { content_height: 0.0, retry_rect: None, nodes };
        }
        DetailState::Missing(why) | DetailState::Failed(why) => {
            let retryable = matches!(detail, DetailState::Failed(_));
            let msg = format!("{DETAIL_UNREAD} {why}");
            let shaped = text.shape(&msg, &body_style, Some(inner_w));
            let msg_y = body.y0 + pad + pad;
            b.text(
                Key::of("naval details error"),
                Point::new(inner_x, widget_core::ctx::baseline(msg_y, c.battle_fact_height, &shaped)),
                &shaped,
                ink(ColourRole::TextSecondary),
            );
            let retry_rect = if retryable {
                Some(draw_retry_button(b, inner_x, msg_y + c.battle_fact_height + gap, c, pad, &strong_style, tokens, text, &mut nodes))
            } else {
                None
            };
            nodes.push(crate::access::Node {
                key: Key::of("naval details error"),
                parent: None,
                role: egui::accesskit::Role::Status,
                actionable: false,
                name: DETAIL_UNREAD.to_owned(),
                value: Some(why.clone()),
                bounds: body,
            });
            b.set_clip(ClipId::WIDGET);
            return DetailsLaid {
                content_height: c.battle_fact_height + c.battle_retry_height + pad + pad,
                retry_rect,
                nodes,
            };
        }
    };

    let settled = data.settled(local_hour, span, as_of);
    let mut y = body.y0 + pad - scroll;
    let start_y = y;
    let fact_h = c.battle_fact_height;
    let row_h = c.battle_detail_row_height;
    let half_w = half((inner_w - gap).max(0.0));

    let (result_text, result_reason, result_missing) = match data.result_at(local_hour, settled, as_of) {
        NavalResultAt::Ongoing => ("Ongoing".to_owned(), None, false),
        NavalResultAt::UnderWay => ("Under way at this hour".to_owned(), None, false),
        NavalResultAt::AttackerWon => ("Attacker won".to_owned(), None, false),
        NavalResultAt::DefenderWon => ("Defender won".to_owned(), None, false),
        NavalResultAt::Missing { label, reason } => (label, Some(reason), true),
    };
    let as_of_text = widget_core::date::format_date_time(if settled { as_of } else { local_hour.min(as_of) });
    let facts = [
        (AS_RECORDED_ON, as_of_text, None, false),
        (RESULT_LABEL, result_text, result_reason, result_missing),
    ];
    for (idx, (label, val, why, missing)) in facts.into_iter().enumerate() {
        let fx = if idx == 0 { inner_x } else { inner_x + half_w + gap };
        let card = Rect::new(fx, y, fx + half_w, y + fact_h);
        if card.y1 > body.y0 && card.y0 < body.y1 {
            b.rect(
                Key::of(("naval fact", idx as u8)),
                card,
                &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
            );
            let lbl = text.shape(label, &label_style, None);
            b.text(
                Key::of(("naval fact lbl", idx as u8)),
                Point::new(card.x0 + pad, widget_core::ctx::baseline(card.y0, fact_h, &lbl)),
                &lbl,
                ink(ColourRole::TextSecondary),
            );
            let vx = card.x0 + pad + lbl.width + pad;
            let shown = match &why {
                Some(w) if missing => format!("{val} · {w}"),
                _ => val.clone(),
            };
            let vs = text.shape(&shown, &strong_style, Some((card.x1 - vx - pad).max(0.0)));
            b.text(
                Key::of(("naval fact val", idx as u8)),
                Point::new(vx, widget_core::ctx::baseline(card.y0, fact_h, &vs)),
                &vs,
                ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of(("naval fact access", idx as u8)),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: label.to_owned(),
            value: Some(match why {
                Some(w) => format!("{val} ({w})"),
                None => val,
            }),
            bounds: card,
        });
    }
    y += fact_h + c.battle_section_gap;

    if let Some(summary) = sinking.summary() {
        let line = format!(
            "{} ({}) · sunk {} · {}",
            summary.ship.as_deref().unwrap_or(SHIP_NAME_UNAVAILABLE),
            summary.class_name.as_deref().unwrap_or(CLASS_UNAVAILABLE),
            widget_core::date::format_date_time(summary.sink_hour),
            summary.cause.as_deref().unwrap_or(NOT_RECORDED_LABEL)
        );
        let card = Rect::new(inner_x, y, inner_x + inner_w, y + fact_h);
        if card.y1 > body.y0 && card.y0 < body.y1 {
            b.rect(
                Key::of("naval sinking card"),
                card,
                &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
            );
            let lbl = text.shape(SINKING_HEADING, &strong_style, None);
            b.text(
                Key::of("naval sinking lbl"),
                Point::new(card.x0 + pad, widget_core::ctx::baseline(card.y0, fact_h, &lbl)),
                &lbl,
                ink(ColourRole::TextPrimary),
            );
            let vx = card.x0 + pad + lbl.width + pad;
            let vs = text.shape(&line, &body_style, Some((card.x1 - vx - pad).max(0.0)));
            b.text(
                Key::of("naval sinking val"),
                Point::new(vx, widget_core::ctx::baseline(card.y0, fact_h, &vs)),
                &vs,
                ink(ColourRole::TextSecondary),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of("naval sinking access"),
            parent: None,
            role: egui::accesskit::Role::Group,
            actionable: false,
            name: SINKING_HEADING.to_owned(),
            value: Some(line),
            bounds: card,
        });
        y += fact_h + c.battle_section_gap;
    }

    let (_, fleets) = data.fleets_at(local_hour, settled, as_of);
    let fleet_headings = [ATTACKING_FLEETS, DEFENDING_FLEETS];
    let fleet_top = y;
    let mut fleet_bottoms = [fleet_top, fleet_top];
    for side in 0..=1 {
        let sx = if side == 0 { inner_x } else { inner_x + half_w + gap };
        let mut sy = fleet_top;
        let head = Rect::new(sx, sy, sx + half_w, sy + row_h);
        if head.y1 > body.y0 && head.y0 < body.y1 {
            b.rect(Key::of(("naval fl head", side as u8)), head, &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)));
            let lbl = text.shape(fleet_headings[side], &strong_style, Some((half_w - pad - pad).max(0.0)));
            b.text(
                Key::of(("naval fl htxt", side as u8)),
                Point::new(sx + pad, widget_core::ctx::baseline(sy, row_h, &lbl)),
                &lbl,
                ink(ColourRole::TextPrimary),
            );
        }
        sy += row_h;
        sy = draw_fleet_side(b, &fleets[side], sx, sy, half_w, row_h, body, side as u8, pad, &body_style, &label_style, tokens, text, &mut nodes);
        fleet_bottoms[side] = sy;
    }
    y = fleet_bottoms[0].max(fleet_bottoms[1]) + c.battle_section_gap;

    let (ship_read, ships) = data.named_ships_at(local_hour, settled, as_of);
    let ships_head = Rect::new(inner_x, y, inner_x + inner_w, y + row_h);
    if ships_head.y1 > body.y0 && ships_head.y0 < body.y1 {
        let heading = text.shape(NAMED_SHIPS_LOST, &strong_style, None);
        b.text(
            Key::of("naval ships head"),
            Point::new(inner_x, widget_core::ctx::baseline(y, row_h, &heading)),
            &heading,
            ink(ColourRole::TextPrimary),
        );
        if let Some(read_h) = ship_read {
            let stamp = format!("read {}", widget_core::date::format_date_time(read_h));
            let s = text.shape(&stamp, &label_style, None);
            b.text(
                Key::of("naval ships stamp"),
                Point::new((inner_x + inner_w - s.width).max(inner_x + heading.width + pad), widget_core::ctx::baseline(y, row_h, &s)),
                &s,
                ink(ColourRole::TextSecondary),
            );
        }
    }
    y += row_h + gap;

    if data.unavailable.is_some() || ship_read.is_none() {
        let r = Rect::new(inner_x, y, inner_x + inner_w, y + row_h);
        if r.y1 > body.y0 && r.y0 < body.y1 {
            let note = text.shape(NAMED_SHIPS_UNAVAILABLE, &label_style, Some(inner_w));
            b.text(
                Key::of("naval ships unavail"),
                Point::new(inner_x + pad, widget_core::ctx::baseline(y, row_h, &note)),
                &note,
                ink(ColourRole::TextSecondary),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of("naval ships unavail access"),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: NAMED_SHIPS_UNAVAILABLE.to_owned(),
            value: data.unavailable.clone(),
            bounds: r,
        });
        y += row_h;
    } else if ships.is_empty() {
        let r = Rect::new(inner_x, y, inner_x + inner_w, y + row_h);
        if r.y1 > body.y0 && r.y0 < body.y1 {
            let note = text.shape(NO_NAMED_SHIPS, &label_style, Some(inner_w));
            b.text(
                Key::of("naval ships empty"),
                Point::new(inner_x + pad, widget_core::ctx::baseline(y, row_h, &note)),
                &note,
                ink(ColourRole::TextSecondary),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of("naval ships empty access"),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: NO_NAMED_SHIPS.to_owned(),
            value: None,
            bounds: r,
        });
        y += row_h;
    } else {
        for (idx, ship) in ships.iter().enumerate() {
            let r = Rect::new(inner_x, y, inner_x + inner_w, y + row_h);
            let name = ship.name.as_deref().unwrap_or(SHIP_NAME_UNAVAILABLE);
            let class = ship.class_name.as_deref().unwrap_or(CLASS_UNAVAILABLE);
            let when = widget_core::date::format_date_time(ship.sink_hour);
            let right_text = match &ship.cause {
                Some(cause) => format!("{class} · {when} · {cause}"),
                None => format!("{class} · {when}"),
            };
            if r.y1 > body.y0 && r.y0 < body.y1 {
                let right_s = text.shape(&right_text, &label_style, Some(half(inner_w)));
                let rx = (r.x1 - pad - right_s.width).max(r.x0 + pad);
                b.text(
                    Key::of(("naval ship right", idx)),
                    Point::new(rx, widget_core::ctx::baseline(r.y0, row_h, &right_s)),
                    &right_s,
                    ink(ColourRole::TextSecondary),
                );
                let left_s = text.shape(name, &body_style, Some((rx - r.x0 - pad - pad).max(0.0)));
                b.text(
                    Key::of(("naval ship name", idx)),
                    Point::new(r.x0 + pad, widget_core::ctx::baseline(r.y0, row_h, &left_s)),
                    &left_s,
                    ink(if ship.name.is_some() { ColourRole::TextPrimary } else { ColourRole::TextSecondary }),
                );
                b.rect(
                    Key::of(("naval ship div", idx)),
                    Rect::new(r.x0 + pad, r.y1 - c.control_stroke, r.x1 - pad, r.y1),
                    &RectStyle::fill(ink(ColourRole::Hairline)),
                );
            }
            nodes.push(crate::access::Node {
                key: Key::of(("naval ship access", idx)),
                parent: None,
                role: egui::accesskit::Role::ListItem,
                actionable: false,
                name: name.to_owned(),
                value: Some(right_text),
                bounds: r,
            });
            y += row_h;
        }
    }

    let content_height = (y + pad - start_y).max(0.0);
    b.set_clip(ClipId::WIDGET);
    DetailsLaid { content_height, retry_rect: None, nodes }
}

#[expect(clippy::too_many_arguments, reason = "draws one side's fleet names or named refusal inside the Details tab")]
fn draw_fleet_side(
    b: &mut SceneBuilder,
    side: &NavalFleetSide,
    sx: f32,
    mut sy: f32,
    width: f32,
    row_h: f32,
    body: Rect,
    side_id: u8,
    pad: f32,
    body_style: &TypeStyle,
    label_style: &TypeStyle,
    tokens: &Tokens,
    text: &dyn TextMeasure,
    nodes: &mut Vec<crate::access::Node>,
) -> f32 {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let room = (width - pad - pad).max(0.0);
    if side.names.is_empty() && side.unknown.is_none() {
        let r = Rect::new(sx, sy, sx + width, sy + row_h);
        if r.y1 > body.y0 && r.y0 < body.y1 {
            let s = text.shape(NO_FLEETS, label_style, Some(room));
            b.text(
                Key::of(("naval fl none", side_id)),
                Point::new(sx + pad, widget_core::ctx::baseline(sy, row_h, &s)),
                &s,
                ink(ColourRole::TextSecondary),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of(("naval fl none access", side_id)),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: NO_FLEETS.to_owned(),
            value: None,
            bounds: r,
        });
        return sy + row_h;
    }
    for (idx, name) in side.names.iter().enumerate() {
        let r = Rect::new(sx, sy, sx + width, sy + row_h);
        if r.y1 > body.y0 && r.y0 < body.y1 {
            let s = text.shape(name, body_style, Some(room));
            b.text(
                Key::of(("naval fl name", side_id, idx)),
                Point::new(sx + pad, widget_core::ctx::baseline(sy, row_h, &s)),
                &s,
                ink(ColourRole::TextPrimary),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of(("naval fl access", side_id, idx)),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: name.clone(),
            value: None,
            bounds: r,
        });
        sy += row_h;
    }
    if let Some(why) = &side.unknown {
        let r = Rect::new(sx, sy, sx + width, sy + row_h);
        if r.y1 > body.y0 && r.y0 < body.y1 {
            let shown = format!("{FLEETS_NOT_RECORDED} · {why}");
            let s = text.shape(&shown, label_style, Some(room));
            b.text(
                Key::of(("naval fl unk", side_id)),
                Point::new(sx + pad, widget_core::ctx::baseline(sy, row_h, &s)),
                &s,
                ink(ColourRole::TextSecondary),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of(("naval fl unk access", side_id)),
            parent: None,
            role: egui::accesskit::Role::ListItem,
            actionable: false,
            name: FLEETS_NOT_RECORDED.to_owned(),
            value: Some(why.clone()),
            bounds: r,
        });
        sy += row_h;
    }
    sy
}

pub fn hover_tooltip_rows(read: &Read<NavalBattleDetail>, as_of: i32) -> Vec<TipRow> {
    let divider_row = |label: &str, value: TipValue, strong: bool, tone: Tone| TipRow {
        divider: true,
        strong,
        tone,
        ..TipRow::new(label, value)
    };
    let indent_row = |label: String, value: TipValue, tone: Tone| TipRow {
        indent: true,
        tone,
        ..TipRow::new(label, value)
    };
    match read {
        Read::Loading => vec![divider_row("Loading battle details…", TipValue::Text(String::new()), false, Tone::Muted)],
        Read::Failed(why) | Read::Missing(why) | Read::Unsupported(why) => {
            vec![divider_row("Couldn’t load battle details.", TipValue::NotRecorded(why.clone()), false, Tone::Muted)]
        }
        Read::Empty => vec![divider_row("Battle details unavailable.", TipValue::Text(String::new()), false, Tone::Muted)],
        Read::Ready(detail) => {
            let mut rows = Vec::new();
            let (_, fleets) = detail.fleets_at(as_of, true, as_of);
            for (index, side) in fleets.iter().enumerate() {
                let heading = if index == 0 { ATTACKING_FLEETS } else { DEFENDING_FLEETS };
                rows.push(divider_row(heading, TipValue::Text(String::new()), true, Tone::Default));
                for name in &side.names {
                    rows.push(indent_row(name.clone(), TipValue::Text(String::new()), Tone::Default));
                }
                if let Some(why) = &side.unknown {
                    rows.push(indent_row("Fleet details unavailable.".to_owned(), TipValue::NotRecorded(why.clone()), Tone::Muted));
                }
                if side.names.is_empty() && side.unknown.is_none() {
                    rows.push(indent_row(NO_FLEETS.to_owned(), TipValue::Text(String::new()), Tone::Default));
                }
            }
            rows.push(divider_row(NAMED_SHIPS_LOST, TipValue::Text(String::new()), true, Tone::Default));
            let (ship_read, ships) = detail.named_ships_at(as_of, true, as_of);
            if detail.unavailable.is_some() || ship_read.is_none() {
                rows.push(TipRow::new(NAMED_SHIPS_UNAVAILABLE, TipValue::Text(String::new())).tone(Tone::Muted));
            } else if ships.is_empty() {
                rows.push(TipRow::new(NO_NAMED_SHIPS, TipValue::Text(String::new())).tone(Tone::Muted));
            } else {
                for ship in ships {
                    let name = ship.name.as_deref().unwrap_or(SHIP_NAME_UNAVAILABLE);
                    let class = ship.class_name.as_deref().unwrap_or(CLASS_UNAVAILABLE);
                    rows.push(indent_row(name.to_owned(), TipValue::Text(class.to_owned()), Tone::Default));
                    rows.push(indent_row("Sunk".to_owned(), TipValue::Text(widget_core::date::format_date_time(ship.sink_hour)), Tone::Default));
                }
            }
            rows
        }
    }
}
