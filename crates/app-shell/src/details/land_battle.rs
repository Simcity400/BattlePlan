use std::sync::Arc;

use game_model::battle_link::HourSpan;
use game_model::land_battle::{
    BattleResult, ChartRun, FIXED5_DECIMALS, Figure, LOSSES_SO_FAR, LandBattleCourse, MergedDesignLoss, ResultAt, SideCountries,
    format_exact_fixed5, format_whole_fixed5, nice_ceiling,
};
use scene_marks::{ClipId, Color, Hatch, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole, TypeStyle};
use widget_core::format::{LOADING_LABEL, NOT_RECORDED_LABEL};
use widget_core::{Fixed, Format};

pub const DETAILS_TAB: &str = "Details";
pub const COURSE_UNREAD: &str = "The battle’s course couldn’t be read.";
pub const READING_COURSE: &str = "Reading the battle’s course…";
pub const TRY_AGAIN: &str = "Try again";
pub const ATTACKER_ROLE: &str = "Attacker";
pub const DEFENDER_ROLE: &str = "Defender";
pub const TERRAIN_LABEL: &str = "Terrain";
pub const RESULT_LABEL: &str = "Result";
pub const CASUALTIES_CHART: &str = "Casualties";
pub const DIVISIONS_CHART: &str = "Divisions";
pub const EQUIPMENT_HEADING: &str = "Equipment lost by design";
pub const NO_EQUIPMENT_LOST: &str = "No equipment lost";
pub const EQUIPMENT_NOT_RECORDED: &str = "Equipment not recorded";
pub const TERRAIN_NOT_RECORDED: &str = "Terrain not recorded";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CourseState {
    Wanted,
    Loading,
    Ready(Arc<LandBattleCourse>),
    Missing(String),
    Failed(String),
}

impl CourseState {
    pub fn course(&self) -> Option<&LandBattleCourse> {
        match self {
            Self::Ready(course) => Some(course),
            _ => None,
        }
    }

    pub fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::Wanted | Self::Loading => {}
            Self::Ready(course) => {
                course.key.hash(hasher);
                course.runs.len().hash(hasher);
                course.reads.len().hash(hasher);
                course.end_hour.hash(hasher);
                course.result.hash(hasher);
                course.terrain.hash(hasher);
                course.place.hash(hasher);
            }
            Self::Missing(why) | Self::Failed(why) => why.hash(hasher),
        }
    }
}

pub struct DetailsLaid {
    pub content_height: f32,
    pub retry_rect: Option<Rect>,
    pub nodes: Vec<crate::access::Node>,
}

pub fn header_title(course: Option<&LandBattleCourse>, fallback: &str) -> String {
    match course.and_then(|c| c.place.as_deref()) {
        Some(place) if !place.is_empty() => place.to_owned(),
        _ => fallback.to_owned(),
    }
}

pub fn header_span(course: Option<&LandBattleCourse>, as_of: i32, clock_span: Option<HourSpan>) -> Option<String> {
    let Some(course) = course else {
        return clock_span.map(|span| widget_core::date::format_date_range(span.first, span.last));
    };
    let end = course.gated_end_hour(as_of);
    let base = if course.result == BattleResult::Ongoing {
        widget_core::date::format_date_range(course.start_hour, as_of)
    } else if let Some(end_hour) = end {
        widget_core::date::format_date_range(course.start_hour, end_hour)
    } else if course.end_seen {
        format!("{} · End not recorded", widget_core::date::format_day(course.start_hour))
    } else {
        widget_core::date::format_day(course.start_hour)
    };
    if !course.start_exact {
        Some(format!("{base} · already under way"))
    } else {
        Some(base)
    }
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

fn side_colours(tokens: &Tokens) -> [Color; 2] {
    let a = tokens.series.slot(0).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Accent).into());
    let d = tokens.series.slot(1).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Negative).into());
    [a, d]
}

fn half(v: f32) -> f32 {
    f32::midpoint(v, 0.0)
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

#[expect(clippy::too_many_arguments, reason = "draws both land-battle side cards with figures, missing reasons and accessibility nodes")]
pub fn lay_sides(
    b: &mut SceneBuilder,
    rect: Rect,
    course: &CourseState,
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

    let (countries, figures) = match course {
        CourseState::Ready(data) => {
            let settled = data.settled(local_hour, span, as_of);
            let who = data.countries_at(local_hour, settled);
            let figs = data.figures_at(local_hour, settled, as_of, widget_core::date::format_date_time);
            (Some(who), Some(figs))
        }
        _ => (None, None),
    };

    for side in 0..=1 {
        let x0 = if side == 0 { rect.x0 + pad } else { rect.x0 + pad + col_w + gap };
        let card = Rect::new(x0, rect.y0, x0 + col_w, rect.y1);
        b.rect(
            Key::of(("land side card", side as u8)),
            card,
            &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
        );
        let bar = Rect::new(card.x0, card.y0, card.x0 + c.control_stroke + c.control_stroke, card.y1);
        b.rect(Key::of(("land side tint", side as u8)), bar, &RectStyle::fill(tint[side]));

        let inner_x = card.x0 + pad;
        let inner_w = (card.width() - pad - pad).max(0.0);
        let top_h = c.battle_side_row_height;
        let role_shaped = text.shape(roles[side], &role_style, None);
        let role_x = (card.x1 - pad - role_shaped.width).max(inner_x);
        b.text(
            Key::of(("land side role", side as u8)),
            Point::new(role_x, widget_core::ctx::baseline(card.y0 + gap, top_h, &role_shaped)),
            &role_shaped,
            ink(ColourRole::TextSecondary),
        );

        let who_room = (role_x - inner_x - gap).max(0.0);
        let (who_text, who_missing) = match &countries {
            Some(who) => countries_summary(&who[side], resolve_country),
            None => match course {
                CourseState::Wanted | CourseState::Loading => (LOADING_LABEL.to_owned(), None),
                CourseState::Missing(why) | CourseState::Failed(why) => ("Countries not recorded".to_owned(), Some(why.clone())),
                CourseState::Ready(_) => unreachable!(),
            },
        };
        let who_shaped = text.shape(&who_text, &body_style, Some(who_room));
        let who_ink = if who_missing.is_some() { ColourRole::TextSecondary } else { ColourRole::TextPrimary };
        b.text(
            Key::of(("land side who", side as u8)),
            Point::new(inner_x, widget_core::ctx::baseline(card.y0 + gap, top_h, &who_shaped)),
            &who_shaped,
            ink(who_ink),
        );

        let fig_y = card.y0 + gap + top_h + gap;
        let fig_h = (card.y1 - fig_y - gap).max(0.0);
        let cell_w = half(half(inner_w));
        let items: [(&str, String, Option<String>, bool, bool); 4] = match &figures {
            Some(figs) => {
                let s = &figs[side];
                [
                    figure_display("Divisions", &s.divisions, format_u32, None),
                    figure_display("Men", &s.men, format_int, None),
                    figure_display("Casualties", &s.casualties, format_int, None),
                    figure_display("IC lost", &s.ic_fixed5, format_ic_whole, Some(format_exact_fixed5)),
                ]
            }
            None => {
                let (shown, why, missing) = match course {
                    CourseState::Wanted | CourseState::Loading => (LOADING_LABEL.to_owned(), None, true),
                    CourseState::Missing(why) | CourseState::Failed(why) => (NOT_RECORDED_LABEL.to_owned(), Some(why.clone()), true),
                    CourseState::Ready(_) => unreachable!(),
                };
                [
                    ("Divisions", shown.clone(), why.clone(), false, missing),
                    ("Men", shown.clone(), why.clone(), false, missing),
                    ("Casualties", shown.clone(), why.clone(), false, missing),
                    ("IC lost", shown, why, false, missing),
                ]
            }
        };

        let mut summary_parts = Vec::with_capacity(items.len());
        for (col, (label, shown, reason, so_far, missing)) in items.into_iter().enumerate() {
            let fx = inner_x + cell_w * col as f32;
            let cell = Rect::new(fx, fig_y, fx + cell_w, fig_y + fig_h);
            let lbl = text.shape(label, &quiet_style, Some(cell_w));
            b.text(
                Key::of(("land fig label", side as u8, col as u8)),
                Point::new(fx, widget_core::ctx::baseline(cell.y0, half(fig_h), &lbl)),
                &lbl,
                ink(ColourRole::TextSecondary),
            );
            let display = if so_far { format!("≥ {shown}") } else { shown.clone() };
            let val = text.shape(&display, &figure_style, Some(cell_w));
            let val_ink = if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary };
            b.text(
                Key::of(("land fig value", side as u8, col as u8)),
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
            key: Key::of(("land side access", side as u8)),
            parent: None,
            role: egui::accesskit::Role::Group,
            actionable: false,
            name: roles[side].to_owned(),
            value: Some(side_value),
            bounds: card,
        });
    }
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

#[expect(clippy::too_many_arguments, reason = "lays out the scrollable land battle Details tab: facts, two course charts, and per-side equipment tables")]
pub fn lay_details(
    b: &mut SceneBuilder,
    body: Rect,
    course: &CourseState,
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
    let figure_style = tokens.type_scale.get(TypeRole::Figure);

    let mut nodes = Vec::new();
    let clip = b.clip(body);
    b.set_clip(clip);

    let inner_x = body.x0 + pad;
    let inner_w = (body.width() - pad - pad).max(0.0);

    let data = match course {
        CourseState::Ready(data) => data,
        CourseState::Wanted | CourseState::Loading => {
            let shaped = text.shape(READING_COURSE, &body_style, Some(inner_w));
            b.text(
                Key::of("land details loading"),
                Point::new(body.x0 + half(body.width() - shaped.width), widget_core::ctx::baseline(body.y0, body.height(), &shaped)),
                &shaped,
                ink(ColourRole::TextSecondary),
            );
            nodes.push(crate::access::Node {
                key: Key::of("land details loading"),
                parent: None,
                role: egui::accesskit::Role::Status,
                actionable: false,
                name: READING_COURSE.to_owned(),
                value: None,
                bounds: body,
            });
            b.set_clip(ClipId::WIDGET);
            return DetailsLaid { content_height: 0.0, retry_rect: None, nodes };
        }
        CourseState::Missing(why) | CourseState::Failed(why) => {
            let retryable = matches!(course, CourseState::Failed(_));
            let msg = format!("{COURSE_UNREAD} {why}");
            let shaped = text.shape(&msg, &body_style, Some(inner_w));
            let msg_y = body.y0 + pad + pad;
            b.text(
                Key::of("land details error"),
                Point::new(inner_x, widget_core::ctx::baseline(msg_y, c.battle_fact_height, &shaped)),
                &shaped,
                ink(ColourRole::TextSecondary),
            );
            let retry_rect = if retryable {
                let btn = Rect::new(
                    inner_x,
                    msg_y + c.battle_fact_height + gap,
                    inner_x + c.battle_retry_width,
                    msg_y + c.battle_fact_height + gap + c.battle_retry_height,
                );
                b.rect(
                    Key::of("land details retry fill"),
                    btn,
                    &RectStyle::fill(ink(ColourRole::FillControlHover)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::HairlineStrong)),
                );
                let lbl = text.shape(TRY_AGAIN, &strong_style, None);
                b.text(
                    Key::of("land details retry"),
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
                Some(btn)
            } else {
                None
            };
            nodes.push(crate::access::Node {
                key: Key::of("land details error"),
                parent: None,
                role: egui::accesskit::Role::Status,
                actionable: false,
                name: COURSE_UNREAD.to_owned(),
                value: Some(why.clone()),
                bounds: body,
            });
            b.set_clip(ClipId::WIDGET);
            return DetailsLaid { content_height: c.battle_fact_height + c.battle_retry_height + pad + pad, retry_rect, nodes };
        }
    };

    let settled = data.settled(local_hour, span, as_of);
    let mut y = body.y0 + pad - scroll;
    let start_y = y;

    let fact_h = c.battle_fact_height;
    let half_w = half((inner_w - gap).max(0.0));

    let (terrain_text, terrain_reason, terrain_missing) = match (&data.terrain, &data.terrain_missing) {
        (Some(name), why) => (name.clone(), why.clone(), false),
        (None, Some(why)) => (TERRAIN_NOT_RECORDED.to_owned(), Some(why.clone()), true),
        (None, None) => (TERRAIN_NOT_RECORDED.to_owned(), Some(game_model::land_battle::TERRAIN_PROVINCE_MISSING.to_owned()), true),
    };
    let (result_text, result_reason, result_missing) = match data.result_at(local_hour, settled) {
        ResultAt::Ongoing => ("Ongoing".to_owned(), None, false),
        ResultAt::UnderWay => ("Under way at this hour".to_owned(), None, false),
        ResultAt::AttackerWon => ("Attacker won".to_owned(), None, false),
        ResultAt::DefenderWon => ("Defender won".to_owned(), None, false),
        ResultAt::Missing { label, reason } => (label, Some(reason), true),
    };

    let facts = [
        (TERRAIN_LABEL, terrain_text, terrain_reason, terrain_missing),
        (RESULT_LABEL, result_text, result_reason, result_missing),
    ];
    for (idx, (label, value, reason, missing)) in facts.into_iter().enumerate() {
        let fx = if idx == 0 { inner_x } else { inner_x + half_w + gap };
        let card = Rect::new(fx, y, fx + half_w, y + fact_h);
        if card.y1 > body.y0 && card.y0 < body.y1 {
            b.rect(
                Key::of(("land fact", idx as u8)),
                card,
                &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
            );
            let lbl = text.shape(label, &label_style, None);
            b.text(
                Key::of(("land fact label", idx as u8)),
                Point::new(card.x0 + pad, widget_core::ctx::baseline(card.y0, fact_h, &lbl)),
                &lbl,
                ink(ColourRole::TextSecondary),
            );
            let val_x = card.x0 + pad + lbl.width + pad;
            let shown = match &reason {
                Some(why) if missing => format!("{value} · {why}"),
                _ => value.clone(),
            };
            let val = text.shape(&shown, &strong_style, Some((card.x1 - val_x - pad).max(0.0)));
            b.text(
                Key::of(("land fact val", idx as u8)),
                Point::new(val_x, widget_core::ctx::baseline(card.y0, fact_h, &val)),
                &val,
                ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
            );
        }
        nodes.push(crate::access::Node {
            key: Key::of(("land fact access", idx as u8)),
            parent: None,
            role: egui::accesskit::Role::Label,
            actionable: false,
            name: label.to_owned(),
            value: Some(match reason {
                Some(why) => format!("{value} ({why})"),
                None => value,
            }),
            bounds: card,
        });
    }
    y += fact_h + c.battle_section_gap;

    let course_start = span.map_or(data.start_hour, |s| s.first);
    let last_read = data.reads.last().map_or(course_start, |r| r.hour);
    let course_end = span.map_or(last_read.max(course_start), |s| if settled { s.last.max(last_read) } else { s.last });
    let chart_at = if settled { course_end } else { local_hour.min(course_end) };
    let chart_until = course_start.max(chart_at);
    let cas_series = data.casualty_series(chart_until);
    let div_series = data.division_series(chart_until);
    let missing_gaps = data.missing_spans(course_start, chart_until);
    let tints = side_colours(tokens);

    let chart_h = c.battle_chart_height;
    let charts = [
        (CASUALTIES_CHART, &cas_series, 0u8),
        (DIVISIONS_CHART, &div_series, 1u8),
    ];
    for (title, series, cid) in charts {
        let cx = if cid == 0 { inner_x } else { inner_x + half_w + gap };
        let rect = Rect::new(cx, y, cx + half_w, y + chart_h);
        if rect.y1 > body.y0 && rect.y0 < body.y1 {
            draw_course_chart(b, rect, title, cid, series, &missing_gaps, course_start, chart_until, local_hour, tints, c, tokens, text);
        }
        let atk_last = series[0].last().map(|r| format_int(r.value)).unwrap_or_else(|| NOT_RECORDED_LABEL.to_owned());
        let def_last = series[1].last().map(|r| format_int(r.value)).unwrap_or_else(|| NOT_RECORDED_LABEL.to_owned());
        nodes.push(crate::access::Node {
            key: Key::of(("land chart access", cid)),
            parent: None,
            role: egui::accesskit::Role::Group,
            actionable: false,
            name: format!("{title} chart"),
            value: Some(format!("{ATTACKER_ROLE}: {atk_last}, {DEFENDER_ROLE}: {def_last}")),
            bounds: rect,
        });
    }
    y += chart_h + c.battle_section_gap;

    let eq = data.equipment_at(local_hour, settled, as_of);
    let eq_head_rect = Rect::new(inner_x, y, inner_x + inner_w, y + c.battle_detail_row_height);
    if eq_head_rect.y1 > body.y0 && eq_head_rect.y0 < body.y1 {
        let heading = text.shape(EQUIPMENT_HEADING, &strong_style, None);
        b.text(
            Key::of("land eq heading"),
            Point::new(inner_x, widget_core::ctx::baseline(eq_head_rect.y0, c.battle_detail_row_height, &heading)),
            &heading,
            ink(ColourRole::TextPrimary),
        );
        if let Some(eq_read) = &eq {
            let tag = if eq_read.terminal { "Final" } else { "So far" };
            let stamp = format!("{tag} · read {}", widget_core::date::format_date_time(eq_read.hour));
            let stamp_shaped = text.shape(&stamp, &label_style, None);
            b.text(
                Key::of("land eq stamp"),
                Point::new((inner_x + inner_w - stamp_shaped.width).max(inner_x + heading.width + pad), widget_core::ctx::baseline(eq_head_rect.y0, c.battle_detail_row_height, &stamp_shaped)),
                &stamp_shaped,
                ink(ColourRole::TextSecondary),
            );
        }
    }
    y += c.battle_detail_row_height + gap;

    let row_h = c.battle_detail_row_height;
    let eq_top = y;
    let mut side_bottoms = [eq_top, eq_top];
    for side in 0..=1 {
        let sx = if side == 0 { inner_x } else { inner_x + half_w + gap };
        let role = if side == 0 { ATTACKER_ROLE } else { DEFENDER_ROLE };
        let mut sy = eq_top;
        let side_data = eq.as_ref().map(|e| &e.sides[side]);
        let total_text = match side_data {
            Some(Ok(list)) => {
                let sum = list.iter().fold(0_i64, |acc, item| acc.saturating_add(item.amount_raw));
                format!("Lost · {}", format_ic_whole(sum))
            }
            _ => "Lost".to_owned(),
        };
        let head = Rect::new(sx, sy, sx + half_w, sy + row_h);
        if head.y1 > body.y0 && head.y0 < body.y1 {
            b.rect(
                Key::of(("land eq col head", side as u8)),
                head,
                &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)),
            );
            let left = text.shape(role, &strong_style, None);
            let right = text.shape(&total_text, &label_style, None);
            b.text(Key::of(("land eq col role", side as u8)), Point::new(sx + pad, widget_core::ctx::baseline(sy, row_h, &left)), &left, ink(ColourRole::TextPrimary));
            b.text(Key::of(("land eq col tot", side as u8)), Point::new(sx + half_w - pad - right.width, widget_core::ctx::baseline(sy, row_h, &right)), &right, ink(ColourRole::TextSecondary));
        }
        sy += row_h;

        match side_data {
            None => {
                draw_eq_note(b, Rect::new(sx, sy, sx + half_w, sy + row_h), body, side as u8, EQUIPMENT_NOT_RECORDED, Some(game_model::land_battle::NO_EQUIPMENT_READ), pad, &label_style, tokens, text, &mut nodes);
                sy += row_h;
            }
            Some(Err(why)) => {
                draw_eq_note(b, Rect::new(sx, sy, sx + half_w, sy + row_h), body, side as u8, EQUIPMENT_NOT_RECORDED, Some(why), pad, &label_style, tokens, text, &mut nodes);
                sy += row_h;
            }
            Some(Ok(list)) if list.is_empty() => {
                draw_eq_note(b, Rect::new(sx, sy, sx + half_w, sy + row_h), body, side as u8, NO_EQUIPMENT_LOST, None, pad, &label_style, tokens, text, &mut nodes);
                sy += row_h;
            }
            Some(Ok(list)) => {
                for (row_idx, item) in list.iter().enumerate() {
                    let r = Rect::new(sx, sy, sx + half_w, sy + row_h);
                    draw_eq_row(b, r, body, side as u8, row_idx, item, pad, c, &body_style, &figure_style, tokens, text, &mut nodes);
                    sy += row_h;
                }
            }
        }
        side_bottoms[side] = sy;
    }

    let bottom = side_bottoms[0].max(side_bottoms[1]) + pad;
    b.set_clip(ClipId::WIDGET);
    DetailsLaid {
        content_height: (bottom - start_y).max(0.0),
        retry_rect: None,
        nodes,
    }
}

#[expect(clippy::too_many_arguments, reason = "draws one land-battle course step chart with hatched gaps and local-clock cursor")]
fn draw_course_chart(
    b: &mut SceneBuilder,
    rect: Rect,
    title: &str,
    cid: u8,
    series: &[Vec<ChartRun>; 2],
    gaps: &[HourSpan],
    start: i32,
    until: i32,
    local_hour: i32,
    tints: [Color; 2],
    c: &ChromeStyle,
    tokens: &Tokens,
    text: &dyn TextMeasure,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = tokens.space.get(SpaceRole::Xs);
    let strong = tokens.type_scale.get(TypeRole::BodyStrong);
    let label = tokens.type_scale.get(TypeRole::Label);

    b.rect(
        Key::of(("land chart bg", cid)),
        rect,
        &RectStyle::fill(ink(ColourRole::FillControl)).radius(half(pad)).stroke(c.control_stroke, ink(ColourRole::Hairline)),
    );

    let head_h = c.battle_chart_head_height;
    let foot_h = c.battle_chart_foot_height;
    let axis_w = c.battle_chart_axis_width;

    let title_shaped = text.shape(title, &strong, None);
    b.text(
        Key::of(("land chart title", cid)),
        Point::new(rect.x0 + pad, widget_core::ctx::baseline(rect.y0, head_h, &title_shaped)),
        &title_shaped,
        ink(ColourRole::TextPrimary),
    );

    let sw = c.battle_chart_swatch_size;
    let def_lbl = text.shape(DEFENDER_ROLE, &label, None);
    let atk_lbl = text.shape(ATTACKER_ROLE, &label, None);
    let def_x = rect.x1 - pad - def_lbl.width;
    let def_sw_x = def_x - gap - sw;
    let atk_x = def_sw_x - pad - atk_lbl.width;
    let atk_sw_x = atk_x - gap - sw;
    let sw_y = rect.y0 + half(head_h - sw);
    b.rect(Key::of(("land chart sw", cid, 0u8)), Rect::new(atk_sw_x, sw_y, atk_sw_x + sw, sw_y + sw), &RectStyle::fill(tints[0]));
    b.text(Key::of(("land chart lg", cid, 0u8)), Point::new(atk_x, widget_core::ctx::baseline(rect.y0, head_h, &atk_lbl)), &atk_lbl, ink(ColourRole::TextSecondary));
    b.rect(Key::of(("land chart sw", cid, 1u8)), Rect::new(def_sw_x, sw_y, def_sw_x + sw, sw_y + sw), &RectStyle::fill(tints[1]));
    b.text(Key::of(("land chart lg", cid, 1u8)), Point::new(def_x, widget_core::ctx::baseline(rect.y0, head_h, &def_lbl)), &def_lbl, ink(ColourRole::TextSecondary));

    let plot = Rect::new(rect.x0 + axis_w, rect.y0 + head_h, (rect.x1 - pad).max(rect.x0 + axis_w), (rect.y1 - foot_h).max(rect.y0 + head_h));
    b.rect(Key::of(("land chart plot", cid)), plot, &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).stroke(c.control_stroke, ink(ColourRole::Hairline)));

    let max_val = series
        .iter()
        .flatten()
        .map(|r| r.value)
        .max()
        .unwrap_or(0)
        .max(1);
    let ceil_int = nice_ceiling(max_val);
    let ceil = ceil_int as f64;

    let top_lbl = text.shape(&format_int(ceil_int), &label, Some((axis_w - gap).max(0.0)));
    let zero_lbl = text.shape("0", &label, None);
    b.text(
        Key::of(("land chart ymax", cid)),
        Point::new((plot.x0 - gap - top_lbl.width).max(rect.x0), plot.y0 + top_lbl.ascent),
        &top_lbl,
        ink(ColourRole::TextTertiary),
    );
    b.text(
        Key::of(("land chart ymin", cid)),
        Point::new((plot.x0 - gap - zero_lbl.width).max(rect.x0), plot.y1),
        &zero_lbl,
        ink(ColourRole::TextTertiary),
    );

    let span_hours = f64::from((until - start).max(1));
    let x_of = |hour: i32| -> f32 {
        let frac = ((f64::from(hour) - f64::from(start)) / span_hours).clamp(0.0, 1.0) as f32;
        plot.x0 + frac * plot.width()
    };
    let y_of = |val: i64| -> f32 {
        let frac = (val.max(0) as f64 / ceil).clamp(0.0, 1.0) as f32;
        plot.y1 - frac * plot.height()
    };

    let hatch = Hatch {
        pitch: c.battle_chart_hatch_pitch,
        width: c.control_stroke,
        radius: 0.0,
        line: ink(ColourRole::TextTertiary).with_alpha(c.disabled_opacity),
        ground: ink(ColourRole::SurfaceCanvas),
    };
    for (gi, g) in gaps.iter().enumerate() {
        let gx0 = x_of(g.first);
        let gx1 = x_of(g.last.saturating_add(1)).max(gx0 + c.control_stroke);
        b.hatch(Key::of(("land chart gap", cid, gi)), Rect::new(gx0, plot.y0, gx1.min(plot.x1), plot.y1), &hatch);
    }

    for (side, runs) in series.iter().enumerate() {
        let color = tints[side];
        let mut prev_end: Option<Point> = None;
        for (ri, run) in runs.iter().enumerate() {
            let x0 = x_of(run.first_hour);
            let x1 = x_of(run.last_hour.saturating_add(1).min(until)).max(x0);
            let y = y_of(run.value);
            if !run.break_before
                && let Some(prev) = prev_end
            {
                b.line(Key::of(("land chart step", cid, side as u8, ri)), (prev, Point::new(x0, y)), c.battle_chart_line_width, color);
            }
            b.line(Key::of(("land chart seg", cid, side as u8, ri)), (Point::new(x0, y), Point::new(x1, y)), c.battle_chart_line_width, color);
            prev_end = Some(Point::new(x1, y));
        }
    }

    let cursor_x = x_of(local_hour.clamp(start, until));
    b.line(Key::of(("land chart cursor", cid)), (Point::new(cursor_x, plot.y0), Point::new(cursor_x, plot.y1)), c.control_stroke, ink(ColourRole::FocusRing));

    let first_day = text.shape(&widget_core::date::format_day(start), &label, None);
    let last_day = text.shape(&widget_core::date::format_day(until), &label, None);
    b.text(
        Key::of(("land chart x0", cid)),
        Point::new(plot.x0, widget_core::ctx::baseline(plot.y1, foot_h, &first_day)),
        &first_day,
        ink(ColourRole::TextTertiary),
    );
    b.text(
        Key::of(("land chart x1", cid)),
        Point::new((plot.x1 - last_day.width).max(plot.x0 + first_day.width + gap), widget_core::ctx::baseline(plot.y1, foot_h, &last_day)),
        &last_day,
        ink(ColourRole::TextTertiary),
    );
}

#[expect(clippy::too_many_arguments, reason = "draws a single equipment status/missing note line inside the scrolled details section")]
fn draw_eq_note(
    b: &mut SceneBuilder,
    rect: Rect,
    body: Rect,
    side: u8,
    label: &str,
    reason: Option<&str>,
    pad: f32,
    style: &TypeStyle,
    tokens: &Tokens,
    text: &dyn TextMeasure,
    nodes: &mut Vec<crate::access::Node>,
) {
    let shown = match reason {
        Some(why) => format!("{label} · {why}"),
        None => label.to_owned(),
    };
    if rect.y1 > body.y0 && rect.y0 < body.y1 {
        let shaped = text.shape(&shown, style, Some((rect.width() - pad - pad).max(0.0)));
        b.text(
            Key::of(("land eq note", side)),
            Point::new(rect.x0 + pad, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)),
            &shaped,
            tokens.colour(ColourRole::TextSecondary).into(),
        );
    }
    nodes.push(crate::access::Node {
        key: Key::of(("land eq note access", side)),
        parent: None,
        role: egui::accesskit::Role::ListItem,
        actionable: false,
        name: label.to_owned(),
        value: reason.map(str::to_owned),
        bounds: rect,
    });
}

#[expect(clippy::too_many_arguments, reason = "draws a single equipment design loss row with exact count and IC")]
fn draw_eq_row(
    b: &mut SceneBuilder,
    rect: Rect,
    body: Rect,
    side: u8,
    row_idx: usize,
    item: &MergedDesignLoss,
    pad: f32,
    c: &ChromeStyle,
    body_style: &TypeStyle,
    figure_style: &TypeStyle,
    tokens: &Tokens,
    text: &dyn TextMeasure,
    nodes: &mut Vec<crate::access::Node>,
) {
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let whole = format_ic_whole(item.amount_raw);
    let value_str = match item.ic_fixed5 {
        Some(ic) => format!("{whole} ({} IC)", format_ic_whole(ic)),
        None => whole.clone(),
    };
    let name_str = if item.designs > 1 { format!("{} ({} designs)", item.name, item.designs) } else { item.name.clone() };
    if rect.y1 > body.y0 && rect.y0 < body.y1 {
        let val_shaped = text.shape(&value_str, figure_style, None);
        let val_x = (rect.x1 - pad - val_shaped.width).max(rect.x0 + pad);
        b.text(
            Key::of(("land eq val", side, row_idx)),
            Point::new(val_x, widget_core::ctx::baseline(rect.y0, rect.height(), &val_shaped)),
            &val_shaped,
            ink(ColourRole::TextPrimary),
        );
        let name_room = (val_x - rect.x0 - pad - pad).max(0.0);
        let name_shaped = text.shape(&name_str, body_style, Some(name_room));
        let name_ink = if item.name_missing.is_some() { ColourRole::TextSecondary } else { ColourRole::TextPrimary };
        b.text(
            Key::of(("land eq name", side, row_idx)),
            Point::new(rect.x0 + pad, widget_core::ctx::baseline(rect.y0, rect.height(), &name_shaped)),
            &name_shaped,
            ink(name_ink),
        );
        b.rect(
            Key::of(("land eq div", side, row_idx)),
            Rect::new(rect.x0 + pad, rect.y1 - c.control_stroke, rect.x1 - pad, rect.y1),
            &RectStyle::fill(ink(ColourRole::Hairline)),
        );
    }
    let exact = format_exact_fixed5(item.amount_raw);
    let spoken = match (item.ic_fixed5, &item.name_missing) {
        (Some(ic), Some(why)) => format!("{exact} ({} IC; {why})", format_exact_fixed5(ic)),
        (Some(ic), None) => format!("{exact} ({} IC)", format_exact_fixed5(ic)),
        (None, Some(why)) => format!("{exact} ({why})"),
        (None, None) => exact,
    };
    nodes.push(crate::access::Node {
        key: Key::of(("land eq access", side, row_idx)),
        parent: None,
        role: egui::accesskit::Role::ListItem,
        actionable: false,
        name: name_str,
        value: Some(spoken),
        bounds: rect,
    });
}
