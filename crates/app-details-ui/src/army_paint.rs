use widget_core::Resolve;
use std::sync::Arc;

use app_details::details::army::{CLOSE_NAME, FOLLOW_LABEL, FOLLOW_NAME, Held, Hit, Laid, Loaded, Mode, SCOPE_NAME, TRY_AGAIN, format_share, format_value, key, share_fraction, window_title};
use app_details::missing::{BUSY, NOT_RECORDED};
use app_state::details::Read;
use native_land::detail::army_size::{ArmyForceState, ArmyMeasure, ArmyScope, EMPTY_FORCE};
use scene_marks::{ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use widget_data::Format;
use widget_data::art::ArtAtlas;
use widget_core::ctx::baseline;
use widget_data::date::format_date_time;

use crate::parts::half;

#[expect(clippy::too_many_arguments, reason = "draws a header or filter control through the shared adapter and records its hit, node and state")]
fn draw_button(
    b: &mut SceneBuilder,
    hits: &mut Vec<(Rect, Hit)>,
    nodes: &mut Vec<app_base::access::Node>,
    states: &mut Vec<app_base::access::Control>,
    hit: Hit,
    rect: Rect,
    label: &str,
    accessible_name: &str,
    selected: bool,
    disabled: bool,
    focused: bool,
    look: &crate::controls::Look<'_>,
) {
    use crate::controls::{self, Face};
    let k = key(hit);
    let node = if hit == Hit::Close {
        controls::icon_button(b, look, &controls::IconButton { key: k, rect, icon: controls::Icon::Close, name: accessible_name, enabled: !disabled, focused })
    } else {
        let face = match hit {
            Hit::Follow | Hit::Scope => Face::Toggle { pressed: selected },
            Hit::Measure(_) => Face::Option { selected },
            _ => Face::Action,
        };
        let (node, state) = controls::button(b, look, &controls::Button { key: k, rect, label, name: accessible_name, face, enabled: !disabled, focused });
        states.extend(state);
        node
    };
    if !disabled {
        hits.push((rect, hit));
    }
    nodes.push(node);
}

fn button_width(label: &str, pad_x: f32, min_w: f32, tokens: &Tokens, text: &dyn TextMeasure) -> f32 {
    let style = tokens.type_scale.get(TypeRole::Label);
    let shaped = text.shape(label, &style, None);
    (shaped.width + pad_x + pad_x).max(min_w)
}

#[expect(clippy::too_many_arguments, reason = "lays out the Army breakdown detail window in one pass")]
pub fn lay(
    held: &Held,
    read: Option<&Read<Loaded>>,
    size: (f32, f32),
    tokens: &Tokens,
    styles: &FamilyStyles,
    text: &dyn TextMeasure,
    art: &dyn ArtAtlas,
    ppp: f32,
) -> Laid {
    let Mode::Size { subject, hour, measure, scope } = &held.mode;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let (w, h) = size;
    let pad = tokens.space.get(SpaceRole::Sm);
    let gap = styles.chrome.button_gap;
    let header_h = app_state::details::HEADER * ppp;
    let small = chrome_controls::metrics::button(&styles.chrome, chrome_controls::Density::Regular, chrome_controls::Size::Small);
    let btn_h = small.height.min(header_h - pad);
    let btn_y = half(header_h - btn_h).max(0.0);
    let row_h = styles.chrome.row_height;
    let detail_ref = match read {
        Some(Read::Ready(loaded)) => match loaded.as_ref() {
            Loaded::Size(d) => Some(d),
        },
        _ => None,
    };

    let mut b = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let mut states = Vec::new();
    let kit = crate::controls::Look { tokens, styles, text };
    let frame = Rect::new(0.0, 0.0, w, h);
    b.rect(
        Key::of("army size panel"),
        frame,
        &RectStyle::fill(ink(ColourRole::GlassPanelFlat)).radius(tokens.radius.get(styles.chrome.overlay_radius)).stroke(styles.chrome.control_stroke, ink(ColourRole::HairlineStrong)),
    );
    b.rect(
        Key::of("army size header"),
        Rect::new(0.0, 0.0, w, header_h),
        &RectStyle::fill(ink(ColourRole::FillControl)).radius(tokens.radius.get(styles.chrome.overlay_radius)),
    );

    let close_w = btn_h;
    let close_rect = Rect::new((w - pad - close_w).max(0.0), btn_y, (w - pad).max(0.0), btn_y + btn_h);
    let follow_w = button_width(FOLLOW_LABEL, small.pad_x, btn_h, tokens, text);
    let follow_rect = Rect::new((close_rect.x0 - gap - follow_w).max(0.0), btn_y, (close_rect.x0 - gap).max(0.0), btn_y + btn_h);
    let scope_label = scope.short_label();
    let scope_w = button_width(scope_label, small.pad_x, btn_h, tokens, text);
    let scope_rect = Rect::new((follow_rect.x0 - gap - scope_w).max(0.0), btn_y, (follow_rect.x0 - gap).max(0.0), btn_y + btn_h);

    let flag_w = styles.chrome.tooltip_flag_width;
    let flag_h = styles.chrome.tooltip_flag_height;
    let flag_rect = Rect::new(pad, half(header_h - flag_h).max(0.0), pad + flag_w, half(header_h + flag_h));
    let country_art = detail_ref.and_then(|d| d.country_art.as_ref());
    let fallback_tag = detail_ref.map_or(subject.as_str(), |d| d.tag.as_str());
    let wants: Vec<(Arc<str>, scene_marks::ArtSize)> = crate::controls::flag(&mut b, &widget_core::flag::Look { tokens, styles, atlas: art }, Key::of("army size flag"), flag_rect, country_art, fallback_tag).into_iter().collect();

    let title_x = flag_rect.x1 + gap;
    let title_text = window_title(held, read);
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let title_w = (scope_rect.x0 - gap - title_x).max(0.0);
    let shaped_title = text.shape(&title_text, &title_style, Some(title_w));
    b.text(key(Hit::Title), Point::new(title_x, baseline(0.0, header_h, &shaped_title)), &shaped_title, ink(ColourRole::TextPrimary));
    let title_rect = Rect::new(0.0, 0.0, scope_rect.x0.max(0.0), header_h);
    hits.push((title_rect, Hit::Title));
    nodes.push(app_base::access::Node {
        key: key(Hit::Title),
        parent: None,
        role: egui::accesskit::Role::Label,
        actionable: false,
        name: title_text,
        value: Some(format_date_time(*hour)),
        bounds: title_rect,
    });

    draw_button(&mut b, &mut hits, &mut nodes, &mut states, Hit::Scope, scope_rect, scope_label, SCOPE_NAME, *scope == ArmyScope::Host, false, held.ring(Hit::Scope), &kit);
    draw_button(&mut b, &mut hits, &mut nodes, &mut states, Hit::Follow, follow_rect, FOLLOW_LABEL, FOLLOW_NAME, held.following, false, held.ring(Hit::Follow), &kit);
    draw_button(&mut b, &mut hits, &mut nodes, &mut states, Hit::Close, close_rect, "×", CLOSE_NAME, false, false, held.ring(Hit::Close), &kit);

    let mut top = header_h + gap;
    let quiet_style = tokens.type_scale.get(TypeRole::Label);
    let follow_word = if held.following { "Following" } else { "Pinned" };
    let meta = format!("{} · {} · {follow_word}", format_date_time(*hour), scope.label());
    let shaped_meta = text.shape(&meta, &quiet_style, Some((w - pad - pad).max(0.0)));
    b.text(Key::of("army size meta"), Point::new(pad, baseline(top, row_h, &shaped_meta)), &shaped_meta, ink(ColourRole::TextSecondary));
    top += row_h;

    let mut pill_x = pad;
    for m in ArmyMeasure::ALL {
        let label = m.short_label();
        let pw = button_width(label, small.pad_x, btn_h, tokens, text);
        if pill_x > pad && pill_x + pw > w - pad {
            pill_x = pad;
            top += btn_h + gap;
        }
        let pill_rect = Rect::new(pill_x, top, (pill_x + pw).min(w - pad), top + btn_h);
        draw_button(&mut b, &mut hits, &mut nodes, &mut states, Hit::Measure(m), pill_rect, label, m.label(), *measure == m, false, held.ring(Hit::Measure(m)), &kit);
        pill_x = pill_rect.x1 + gap;
    }
    top += btn_h + gap;

    let body = Rect::new(0.0, top, w, (h - pad).max(top));
    hits.push((body, Hit::Body));
    let clip = b.clip(body);
    b.set_clip(clip);

    let mut y = top - held.scroll;
    let start_y = y;
    let content_w = (w - pad - pad).max(0.0);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let fig_style = tokens.type_scale.get(TypeRole::Figure);

    match read {
        None | Some(Read::Loading) => {
            let shaped = text.shape(BUSY, &body_style, Some(content_w));
            b.text(Key::of("army size loading"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Missing(why) | Read::Unsupported(why)) => {
            let shaped = text.shape(why, &body_style, Some(content_w));
            b.text(Key::of("army size missing"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Empty) => {
            let shaped = text.shape(EMPTY_FORCE, &body_style, Some(content_w));
            b.text(Key::of("army size empty"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h;
        }
        Some(Read::Failed(why)) => {
            let shaped = text.shape(why, &body_style, Some(content_w));
            b.text(Key::of("army size failed"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
            y += row_h + gap;
            let rw = button_width(TRY_AGAIN, styles.chrome.button_pad_x, btn_h, tokens, text);
            let retry_rect = Rect::new(pad, y, pad + rw, y + btn_h);
            draw_button(&mut b, &mut hits, &mut nodes, &mut states, Hit::Retry, retry_rect, TRY_AGAIN, TRY_AGAIN, false, false, held.ring(Hit::Retry), &kit);
            y += btn_h + gap;
        }
        Some(Read::Ready(loaded)) => {
            {
                let Loaded::Size(detail) = loaded.as_ref();
                match &detail.state {
                    ArmyForceState::Refused(why) => {
                        let shaped = text.shape(why, &body_style, Some(content_w));
                        b.text(Key::of("army size refused"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h + gap;
                        let rw = button_width(TRY_AGAIN, styles.chrome.button_pad_x, btn_h, tokens, text);
                        let retry_rect = Rect::new(pad, y, pad + rw, y + btn_h);
                        draw_button(&mut b, &mut hits, &mut nodes, &mut states, Hit::Retry, retry_rect, TRY_AGAIN, TRY_AGAIN, false, false, held.ring(Hit::Retry), &kit);
                        y += btn_h + gap;
                    }
                    ArmyForceState::AbsentCountry => {
                        let shaped = text.shape(NOT_RECORDED, &body_style, Some(content_w));
                        b.text(Key::of("army size absent"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    ArmyForceState::NoTotalsForCountry => {
                        let shaped = text.shape(NOT_RECORDED, &body_style, Some(content_w));
                        b.text(Key::of("army size no totals"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    ArmyForceState::AmbiguousHolder(why) => {
                        let shaped = text.shape(why, &body_style, Some(content_w));
                        b.text(Key::of("army size ambig"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                        y += row_h;
                    }
                    ArmyForceState::Recorded | ArmyForceState::EmptyForce => {
                        for reading in &detail.measures {
                            let selected = reading.measure == detail.measure;
                            let row_rect = Rect::new(pad, y, w - pad, y + row_h);
                            if selected {
                                b.rect(
                                    Key::of(("army size chosen bg", reading.measure.as_str())),
                                    row_rect,
                                    &RectStyle::fill(ink(ColourRole::FillControlSelected)).radius(tokens.radius.get(styles.chrome.chip_radius)),
                                );
                            }
                            let (val_text, why, missing) = format_value(&reading.value, &reading.measure.format());
                            let shaped_val = text.shape(&val_text, &fig_style, None);
                            let val_x = (w - pad - gap - shaped_val.width).max(pad);
                            let label_w = (val_x - pad - gap - gap).max(0.0);
                            let shaped_lbl = text.shape(reading.measure.label(), if selected { &title_style } else { &body_style }, Some(label_w));
                            b.text(
                                Key::of(("army size m label", reading.measure.as_str())),
                                Point::new(pad + gap, baseline(y, row_h, &shaped_lbl)),
                                &shaped_lbl,
                                ink(if selected { ColourRole::AccentInk } else { ColourRole::TextPrimary }),
                            );
                            b.text(
                                Key::of(("army size m val", reading.measure.as_str())),
                                Point::new(val_x, baseline(y, row_h, &shaped_val)),
                                &shaped_val,
                                ink(if missing { ColourRole::TextTertiary } else if selected { ColourRole::AccentInk } else { ColourRole::TextPrimary }),
                            );
                            nodes.push(app_base::access::Node {
                                key: Key::of(("army size m node", reading.measure.as_str())),
                                parent: None,
                                role: egui::accesskit::Role::ListItem,
                                actionable: false,
                                name: reading.measure.label().to_owned(),
                                value: Some(match why {
                                    Some(reason) => format!("{val_text}, {reason}"),
                                    None => val_text,
                                }),
                                bounds: row_rect,
                            });
                            y += row_h;
                            if let Some(reason) = why {
                                let shaped_why = text.shape(reason, &quiet_style, Some(content_w));
                                b.text(Key::of(("army size m why", reading.measure.as_str())), Point::new(pad + gap, baseline(y, row_h, &shaped_why)), &shaped_why, ink(ColourRole::TextSecondary));
                                y += row_h;
                            }
                        }

                        y += gap;
                        b.rect(Key::of("army size divider"), Rect::new(pad, y, w - pad, y + tokens.space.get(SpaceRole::Hair)), &RectStyle::fill(ink(ColourRole::Hairline)));
                        y += gap;

                        let heading = text.shape(detail.measure.parts_heading(), &title_style, Some(content_w));
                        b.text(Key::of("army size parts heading"), Point::new(pad, baseline(y, row_h, &heading)), &heading, ink(ColourRole::TextPrimary));
                        y += row_h;

                        if detail.state == ArmyForceState::EmptyForce {
                            let shaped = text.shape(EMPTY_FORCE, &body_style, Some(content_w));
                            b.text(Key::of("army size zero force"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                            y += row_h;
                        } else if let Some(why) = &detail.parts_missing {
                            let said = if detail.measure.has_parts() {
                                widget_data::missing::met(why, None, Some(*hour));
                                NOT_RECORDED
                            } else {
                                why.as_str()
                            };
                            let shaped = text.shape(said, &body_style, Some(content_w));
                            b.text(Key::of("army size parts missing"), Point::new(pad, baseline(y, row_h, &shaped)), &shaped, ink(ColourRole::TextSecondary));
                            y += row_h;
                        } else {
                            let swatch = styles.chrome.tooltip_swatch_size;
                            let bar_h = tokens.space.get(SpaceRole::Xs);
                            let dealt = widget_data::series::SeriesColours::new(tokens).deal(detail.parts.iter().filter_map(|p| p.paint.map(|paint| (p.key.as_str(), paint))).collect::<Vec<_>>());
                            for (idx, part) in detail.parts.iter().enumerate() {
                                let sw_y = y + half(row_h - swatch);
                                let swatch_color = part.paint.map(|p| dealt.paint(&part.key.as_str(), p)).map_or_else(|| ink(ColourRole::Accent), |p| p.map_or_else(|| ink(ColourRole::TextTertiary), |p| p.resolve(tokens)));
                                b.rect(
                                    Key::of(("army size swatch", idx)),
                                    Rect::new(pad, sw_y, pad + swatch, sw_y + swatch),
                                    &RectStyle::fill(swatch_color).radius(styles.chrome.tooltip_swatch_radius),
                                );
                                let (val_text, why, missing) = format_value(&part.value, &Format::Integer);
                                let figure = match part.share_permille {
                                    Some(pm) => format!("{val_text} ({})", format_share(pm)),
                                    None => val_text,
                                };
                                let shaped_fig = text.shape(&figure, &fig_style, None);
                                let fig_x = (w - pad - shaped_fig.width).max(pad + swatch + gap);
                                let lbl_x = pad + swatch + gap;
                                let lbl_w = (fig_x - lbl_x - gap).max(0.0);
                                let shaped_lbl = text.shape(&part.label, &body_style, Some(lbl_w));
                                b.text(Key::of(("army size part lbl", idx)), Point::new(lbl_x, baseline(y, row_h, &shaped_lbl)), &shaped_lbl, ink(ColourRole::TextPrimary));
                                b.text(
                                    Key::of(("army size part fig", idx)),
                                    Point::new(fig_x, baseline(y, row_h, &shaped_fig)),
                                    &shaped_fig,
                                    ink(if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }),
                                );
                                let row_start = y;
                                y += row_h;

                                let track = Rect::new(lbl_x, y, w - pad, y + bar_h);
                                b.rect(Key::of(("army size part track", idx)), track, &RectStyle::fill(ink(ColourRole::BarTrack)).radius(tokens.radius.get(styles.chrome.chip_radius)));
                                if let Some(pm) = part.share_permille {
                                    let fill_w = track.width() * share_fraction(pm);
                                    if fill_w > 0.0 {
                                        b.rect(
                                            Key::of(("army size part fill", idx)),
                                            Rect::new(track.x0, track.y0, track.x0 + fill_w.min(track.width()), track.y1),
                                            &RectStyle::fill(swatch_color).radius(tokens.radius.get(styles.chrome.chip_radius)),
                                        );
                                    }
                                }
                                y += bar_h + styles.chrome.tooltip_row_gap;

                                let note = part.unresolved.as_deref().or(why);
                                if let Some(note) = note {
                                    let shaped_note = text.shape(note, &quiet_style, Some((w - lbl_x - pad).max(0.0)));
                                    b.text(Key::of(("army size part note", idx)), Point::new(lbl_x, baseline(y, row_h, &shaped_note)), &shaped_note, ink(ColourRole::TextSecondary));
                                    y += row_h;
                                }
                                nodes.push(app_base::access::Node {
                                    key: Key::of(("army size part node", idx)),
                                    parent: None,
                                    role: egui::accesskit::Role::ListItem,
                                    actionable: false,
                                    name: part.label.clone(),
                                    value: Some(match note {
                                        Some(note) => format!("{figure}, {note}"),
                                        None => figure,
                                    }),
                                    bounds: Rect::new(pad, row_start, w - pad, y),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    b.set_clip(ClipId::WIDGET);
    let content_height = (y - start_y).max(0.0);
    Laid { build: b.finish(), hits, nodes, states, body, content_height, wants }
}
