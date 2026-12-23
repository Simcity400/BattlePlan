use app_kit::access;
use crate::controls::{self, Icon};
use crate::parts::{Kit, Pointer, half, twice};
use app_details::details::battle::{
    ATTACKER_WON, BATTLE_TIME, BATTLE_WINDOW, CLOSE, DEFENDER_WON, DETAILS_TAB, HIDE_PANEL, Hit, Laid, Local, Look, MAP_TAB, PAUSE, PLAY, SHOW_PANEL, Side, key,
};
use app_details::details::battle_layout::Form;
use app_details::details::{land_battle, naval_battle};
use crate::battle_pane;
use game_model::battle_link::BattleKind;
use game_model::land_battle::ResultAt;
use game_model::naval_battle::NavalResultAt;
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, Tokens, TypeRole};

struct Chip {
    label: &'static str,
    side: usize,
    hour: Option<i32>,
}

fn result(look: &Look<'_>, hour: i32) -> Option<Chip> {
    let held = look.held;
    let span = held.clock.as_ref().map(Local::span);
    match held.kind {
        BattleKind::Land => {
            let course = held.land_course.course()?;
            let settled = course.settled(hour, span, look.as_of);
            match course.result_at(hour, settled) {
                ResultAt::AttackerWon => Some(Chip { label: ATTACKER_WON, side: 0, hour: course.end_hour }),
                ResultAt::DefenderWon => Some(Chip { label: DEFENDER_WON, side: 1, hour: course.end_hour }),
                _ => None,
            }
        }
        BattleKind::Naval => {
            let detail = held.naval_detail.detail()?;
            let settled = detail.settled(hour, span, look.as_of);
            match detail.result_at(hour, settled, look.as_of) {
                NavalResultAt::AttackerWon => Some(Chip { label: ATTACKER_WON, side: 0, hour: detail.result_hour }),
                NavalResultAt::DefenderWon => Some(Chip { label: DEFENDER_WON, side: 1, hour: detail.result_hour }),
                _ => None,
            }
        }
    }
}

fn sides(tokens: &Tokens) -> app_details::details::battle_pane::Sides<Color> {
    side_colours(tokens)
}

pub(crate) fn side_colours(tokens: &Tokens) -> [Color; 2] {
    let attacker = tokens.series.slot(1).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Warning).into());
    let defender = tokens.series.slot(0).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Accent).into());
    [attacker, defender]
}

pub use crate::plate::plate;

pub fn lay(look: &Look<'_>, size: (f32, f32), _ppp: f32, tokens: &Tokens, text: &dyn TextMeasure) -> (scene_marks::Build, Laid) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let f = &styles.frame;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let held = look.held;
    let (w, h) = size;
    let mut b = SceneBuilder::new();
    let mut hits: Vec<(Rect, Hit)> = Vec::new();
    let mut nodes: Vec<access::Node> = Vec::new();
    let mut wants = Vec::new();
    let Some(arranged) = held.arranged else {
        return (b.finish(), Laid { hits, nodes, pane: None, controls: Vec::new(), folds: Vec::new(), track: Rect::new(0.0, 0.0, 0.0, 0.0), content_height: 0.0, max_scroll: 0.0, wants });
    };
    let full = arranged.form == Form::Narrow;
    let radius = if full { 0.0 } else { tokens.radius.get(c.overlay_radius) };
    plate(&mut b, Key::of("battle plate"), Rect::new(0.0, 0.0, w, h), tokens, radius, scene_style::FloatingSurface::Popup, !full);
    let shape = |s: &str, role: TypeRole, room: Option<f32>| text.shape(s, &tokens.type_scale.get(role), room);
    let kit = Kit { tokens, styles: &styles, text };
    let mut states: Vec<access::Control> = Vec::new();
    let hovered = |rect: Rect| held.pane_pointer.is_some_and(|[x, y]| x >= rect.x0 && x < rect.x1 && y >= rect.y0 && y < rect.y1);
    let hour = held.clock.as_ref().map_or(look.as_of, Local::hour);

    let header = arranged.header;
    let rule = c.control_stroke;
    b.rect(Key::of("battle header rule"), Rect::new(0.0, header.y1 - rule, w, header.y1), &RectStyle::fill(ink(ColourRole::HairlineStrong)));
    hits.push((Rect::new(0.0, 0.0, w, header.y1), Hit::Title));
    let control = f.control_height;
    let cy = half(header.height() - control);
    let mut right = w - f.header_pad_right;
    let close = Rect::new(right - control, cy, right, cy + control);
    let button = |b: &mut SceneBuilder, hit: Hit, rect: Rect, icon: Icon, name: &str, on: bool| {
        kit.icon_button(b, key(hit), rect, icon, name, true, held.ring(hit), Pointer { hovered: hovered(rect), pressed: on })
    };
    nodes.push(button(&mut b, Hit::Close, close, Icon::Close, CLOSE, false));
    hits.push((close, Hit::Close));
    right = close.x0 - f.control_gap;
    let alone = held.showing_unlinked_sinking();
    if !alone {
        let panel = Rect::new(right - control, cy, right, cy + control);
        let panel_name = if held.collapsed { SHOW_PANEL } else { HIDE_PANEL };
        nodes.push(button(&mut b, Hit::Panel, panel, Icon::Sidebar, panel_name, !held.collapsed));
        states.push(access::Control::pressed(key(Hit::Panel), !held.collapsed));
        hits.push((panel, Hit::Panel));
        right = panel.x0 - f.control_gap;
    }
    let map_held = look.map_note;
    let side = if map_held.is_some() { Side::Details } else { held.side };
    if !held.collapsed && !alone {
        let labels = [(Side::Details, DETAILS_TAB), (Side::Map, MAP_TAB)];
        let seg_h = control - twice(c.tab_track_pad);
        let widths: Vec<f32> = labels.iter().map(|(_, label)| shape(label, c.tab_font, None).width + twice(c.tab_pad_x)).collect();
        let total = widths.iter().sum::<f32>() + c.tab_gap + twice(c.tab_track_pad);
        let track = Rect::new(right - total, cy, right, cy + control);
        kit.track(&mut b, Key::of("battle side track"), track);
        let mut x = track.x0 + c.tab_track_pad;
        for ((which, label), width) in labels.into_iter().zip(widths) {
            let rect = Rect::new(x, track.y0 + c.tab_track_pad, x + width, track.y0 + c.tab_track_pad + seg_h);
            let on = side == which;
            let held_back = which == Side::Map && map_held.is_some();
            let (_, state) = kit.segment(&mut b, key(Hit::Side(which)), rect, label, label, on, !held_back, hovered(rect), held.ring(Hit::Side(which)));
            states.push(state);
            if !held_back {
                hits.push((rect, Hit::Side(which)));
            }
            let value = match (on, held_back.then_some(map_held).flatten()) {
                (_, Some(why)) => Some(why.to_owned()),
                (true, None) => Some("selected".to_owned()),
                (false, None) => None,
            };
            nodes.push(access::Node { key: key(Hit::Side(which)), parent: None, role: egui::accesskit::Role::Tab, actionable: !held_back, name: label.to_owned(), value, bounds: rect });
            if held_back && hovered(rect)
                && let Some(why) = map_held
            {
                tooltip(&mut b, Key::of("battle map held"), why, rect, (w, arranged.game), tokens, text);
            }
            x += width + c.tab_gap;
        }
        right = track.x0 - f.control_gap;
    }
    if let Some(chip) = result(look, hour) {
        let shaped = shape(chip.label, TypeRole::Ui, None);
        let dot = c.battle_dot_size;
        let width = twice(c.tab_pad_x) + dot + c.battle_dot_size + shaped.width;
        let rect = Rect::new(right - width, cy, right, cy + control);
        let pill = tokens.radius.get(c.round_radius);
        b.rect(Key::of("battle result band"), rect, &RectStyle::fill(ink(c.button_band)).radius(pill).stroke(c.control_stroke, ink(c.control_line)));
        let dx = rect.x0 + c.tab_pad_x;
        b.rect(Key::of("battle result dot"), Rect::new(dx, rect.y0 + half(control - dot), dx + dot, rect.y0 + half(control + dot)), &RectStyle::fill(sides(tokens)[chip.side]).radius(half(dot)));
        b.text(key(Hit::Result), Point::new(dx + dot + c.battle_dot_size, widget_core::ctx::baseline(rect.y0, control, &shaped)), &shaped, ink(ColourRole::TextPrimary));
        hits.push((rect, Hit::Result));
        let when = chip.hour.map(widget_data::date::format_date_time);
        nodes.push(access::Node { key: key(Hit::Result), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: chip.label.to_owned(), value: when.clone(), bounds: rect });
        if hovered(rect) {
            let tip = when.map_or_else(|| chip.label.to_owned(), |when| format!("{} · {when}", chip.label));
            tooltip(&mut b, Key::of("battle result tip"), &tip, rect, (w, arranged.game), tokens, text);
        }
        right = rect.x0 - f.control_gap;
    }
    let mut x = f.header_pad_left;
    let glyph = f.icon_size;
    let icon = if held.kind == BattleKind::Land { Icon::Swords } else { Icon::Anchor };
    controls::glyph(&mut b, &kit.look(), Key::of("battle header icon"), Rect::new(x, half(header.height() - glyph), x + glyph, half(header.height() + glyph)), icon, ColourRole::TextSecondary);
    x += glyph + f.title_gap;
    let (title, summary) = match held.kind {
        BattleKind::Land => {
            let course = held.land_course.course();
            let span = land_battle::header_span(course, look.as_of, held.clock.as_ref().map(Local::span));
            let terrain = course.and_then(|course| course.terrain.clone());
            (land_battle::header_title(course, look.title), [span, terrain].into_iter().flatten().collect::<Vec<_>>().join(" · "))
        }
        BattleKind::Naval => {
            let detail = held.naval_detail.detail();
            let span = naval_battle::header_span(detail, &held.sinking, look.as_of, held.clock.as_ref().map(Local::span));
            (naval_battle::header_title(detail, &held.sinking, look.title), span.unwrap_or_default())
        }
    };
    let room = (right - x).max(0.0);
    let title_shaped = shape(&title, f.title_font, Some(room));
    b.text(key(Hit::Title), Point::new(x, widget_core::ctx::baseline(0.0, header.height(), &title_shaped)), &title_shaped, ink(f.title_ink));
    nodes.push(access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title, value: (!summary.is_empty()).then(|| summary.clone()), bounds: Rect::new(0.0, 0.0, right, header.y1) });
    let sx = x + title_shaped.width + f.title_gap;
    if !summary.is_empty() && sx < right {
        let shaped = shape(&summary, f.summary_font, Some(right - sx));
        b.text(Key::of("battle header summary"), Point::new(sx, widget_core::ctx::baseline(0.0, header.height(), &shaped)), &shaped, ink(f.summary_ink));
    }

    let game = arranged.game;
    b.rect(Key::of("battle game ground"), Rect::new(0.0, header.y1, w, arranged.transport.y0), &RectStyle::fill(ink(ColourRole::SurfaceCanvas)));
    if let Some(backdrop) = &held.backdrop {
        for (at, (tile, art)) in backdrop.tiles.iter().enumerate() {
            let rect = Rect::new(game.x0 + tile.x0, game.y0 + tile.y0, game.x0 + tile.x1, game.y0 + tile.y1);
            b.art(Key::of(("battle backdrop", at as u32)), rect, *art, 0.0, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
        }
    }
    let note = held.battle_note().filter(|_| !look.picture && !alone);
    if let Some(note) = &note {
        let said = shape(if note == app_details::missing::BUSY { app_details::missing::BLANK_VALUE } else { note }, TypeRole::Body, Some(game.width() - twice(f.header_pad_left)));
        let line = said.ascent + said.descent;
        let middle = if held.game_busy() {
            let dots = Rect::new(game.x0, game.y0, game.x1, game.y1 - if said.width > 0.0 { twice(line) } else { 0.0 });
            kit.busy(&mut b, Key::of("battle game busy"), dots, held.pulse_phase());
            half(line)
        } else {
            0.0
        };
        b.text(Key::of("battle game note"), Point::new(game.x0 + half(game.width() - said.width), widget_core::ctx::baseline(game.y0 + middle, game.height(), &said)), &said, ink(ColourRole::TextSecondary));
    }
    if !alone {
        hits.push((game, Hit::Game));
        nodes.push(access::Node { key: key(Hit::Game), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: BATTLE_WINDOW.to_owned(), value: note, bounds: game });
    }

    let mut content_height = 0.0;
    let mut max_scroll = 0.0;
    let mut folds = Vec::new();
    let pane = arranged.pane;
    if let Some(pane) = pane {
        b.rect(Key::of("battle pane ground"), pane, &RectStyle::fill(ink(ColourRole::GlassPanelFlat)));
        let edge = if arranged.stacked { Rect::new(pane.x0, pane.y0, pane.x1, pane.y0 + rule) } else { Rect::new(pane.x0, pane.y0, pane.x0 + rule, pane.y1) };
        b.rect(Key::of("battle pane edge"), edge, &RectStyle::fill(ink(ColourRole::Hairline)));
        if held.showing_unlinked_sinking() {
            let resolve = |slot: u32| (look.countries)(slot).map(|country| country.name);
            let laid = crate::sinking_paint::lay(&mut b, pane, &held.sinking, held.scroll, &resolve, tokens, text);
            content_height = laid.content_height;
            max_scroll = (laid.content_height - pane.height()).max(0.0);
            if let Some(retry) = laid.retry_rect {
                hits.push((retry, Hit::Retry));
            }
            nodes.extend(laid.nodes);
        } else if side == Side::Details {
            let input = battle_pane::Input { held, hour, as_of: look.as_of, countries: look.countries, art: look.art };
            let out = battle_pane::lay(&mut b, pane, &input, tokens, text);
            content_height = out.content_height;
            max_scroll = (out.content_height - pane.height()).max(0.0);
            hits.extend(out.hits);
            nodes.extend(out.nodes);
            states.extend(out.controls);
            folds = out.folds;
            wants.extend(out.wants);
        } else {
            hits.push((pane, Hit::Body));
            nodes.push(access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: MAP_TAB.to_owned(), value: None, bounds: pane });
        }
    }

    let transport = arranged.transport;
    if alone {
        return (b.finish(), Laid { hits, nodes, pane, controls: states, folds, track: transport, content_height, max_scroll, wants });
    }
    b.rect(Key::of("battle transport rule"), Rect::new(0.0, transport.y0, w, transport.y0 + rule), &RectStyle::fill(ink(ColourRole::Hairline)));
    let play_w = c.battle_play_width;
    let play = Rect::new(f.header_pad_left, transport.y0 + half(transport.height() - play_w), f.header_pad_left + play_w, transport.y0 + half(transport.height() + play_w));
    let playing = held.clock.as_ref().is_some_and(Local::playing);
    let playable = held.clock.as_ref().is_some_and(|clock| clock.span().last > clock.span().first);
    kit.play(&mut b, key(Hit::Play), play, playable, Pointer { hovered: hovered(play), pressed: false }, held.ring(Hit::Play));
    controls::glyph(&mut b, &kit.look(), key(Hit::Play), play, if playing { Icon::Pause } else { Icon::Play }, if playable { c.primary_ink } else { ColourRole::TextTertiary });
    hits.push((play, Hit::Play));
    nodes.push(access::Node { key: key(Hit::Play), parent: None, role: egui::accesskit::Role::Button, actionable: playable, name: if playing { PAUSE } else { PLAY }.to_owned(), value: None, bounds: play });
    let mut track = Rect::new(play.x1 + c.battle_track_gap, transport.y0, w - f.header_pad_left, transport.y1);
    if let Some(clock) = &held.clock {
        let knob = half(kit.slider_thumb());
        let date = held.hour_text(clock.hour());
        let date_shaped = shape(&date, TypeRole::FigureStrong, None);
        let span = clock.span();
        if full {
            track = Rect::new(track.x0 + knob, transport.y0 + transport.height() * c.battle_narrow_date_ratio, track.x1 - knob, transport.y1);
        } else {
            b.text(Key::of("battle date"), Point::new(track.x0, widget_core::ctx::baseline(transport.y0, transport.height(), &date_shaped)), &date_shaped, ink(ColourRole::TextPrimary));
            let first = shape(&widget_data::date::format_day(span.first), TypeRole::Label, None);
            let last = shape(&widget_data::date::format_day(span.last), TypeRole::Label, None);
            let left = track.x0 + date_shaped.width.max(c.battle_date_width) + f.title_gap;
            b.text(Key::of("battle first day"), Point::new(left, widget_core::ctx::baseline(transport.y0, transport.height(), &first)), &first, ink(ColourRole::TextTertiary));
            b.text(Key::of("battle last day"), Point::new(track.x1 - last.width, widget_core::ctx::baseline(transport.y0, transport.height(), &last)), &last, ink(ColourRole::TextTertiary));
            track = Rect::new(left + first.width + f.title_gap + knob, transport.y0, track.x1 - last.width - f.title_gap - knob, transport.y1);
        }
        let mid = half(track.y0 + track.y1);
        let length = f64::from((span.last - span.first).max(1));
        let x_of = |hour: f64| track.x0 + ((hour - f64::from(span.first)) / length).clamp(0.0, 1.0) as f32 * track.width();
        for (at, gap) in held.gaps.iter().enumerate() {
            let (first, last) = app_details::details::battle_pane::hour_edges(gap.first, gap.last);
            let x0 = x_of(first);
            let x1 = x_of(last);
            b.rect(Key::of(("battle gap", at)), Rect::new(x0, mid - c.battle_gap_band_half, x1.max(x0 + rule), mid + c.battle_gap_band_half), &RectStyle::fill(ink(ColourRole::TextTertiary).with_alpha(c.disabled_opacity)));
        }
        let at = if span.last > span.first { ((clock.position() - f64::from(span.first)) / length).clamp(0.0, 1.0) as f32 } else { 1.0 };
        let knob_x = track.x0 + track.width() * at;
        let scrub = Rect::new(track.x0 - knob, transport.y0, track.x1 + knob, transport.y1);
        let live = chrome_controls::scene::Live { hovered: hovered(scrub), ring: held.ring(Hit::Scrub), held: !playable, ..Default::default() };
        kit.slider(&mut b, Key::of("battle slider"), Rect::new(scrub.x0, mid - knob, scrub.x1, mid + knob), at, live);
        if full {
            let x = (knob_x - half(date_shaped.width)).clamp(play.x1 + f.title_gap, w - f.header_pad_left - date_shaped.width);
            b.text(Key::of("battle date"), Point::new(x, widget_core::ctx::baseline(transport.y0, half(transport.height()), &date_shaped)), &date_shaped, ink(ColourRole::TextPrimary));
        }
        hits.push((scrub, Hit::Scrub));
        nodes.push(access::Node { key: key(Hit::Scrub), parent: None, role: egui::accesskit::Role::Slider, actionable: playable, name: BATTLE_TIME.to_owned(), value: Some(date), bounds: scrub });
    } else {
        let why = held.battle_note().filter(|_| !held.game_busy()).unwrap_or_default();
        let shaped = shape(&why, TypeRole::Label, Some(track.width().max(0.0)));
        b.text(Key::of("battle unplayable"), Point::new(track.x0, widget_core::ctx::baseline(transport.y0, transport.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    let track = Rect::new(track.x0, transport.y0, track.x1, transport.y1);
    (b.finish(), Laid { hits, nodes, pane, controls: states, folds, track, content_height, max_scroll, wants })
}

fn tooltip(b: &mut SceneBuilder, key: Key, label: &str, anchor: Rect, (width, game): (f32, Rect), tokens: &Tokens, text: &dyn TextMeasure) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let shaped = text.shape(label, &tokens.type_scale.get(c.tooltip_font), Some(c.tooltip_max_width));
    let w = shaped.width + twice(c.tooltip_pad_x);
    let h = shaped.ascent + shaped.descent + twice(c.tooltip_pad_y);
    let x = (anchor.x0 + half(anchor.width() - w)).clamp(0.0, (width - w).max(0.0));
    let y = anchor.y1 + c.tooltip_offset;
    let below = Rect::new(x, y, x + w, y + h);
    let over_game = below.x1 > game.x0 && below.x0 < game.x1 && below.y1 > game.y0 && below.y0 < game.y1;
    let rect = if over_game {
        let x = (anchor.x0 - c.tooltip_offset - w).max(0.0);
        let y = anchor.y0 + half(anchor.height() - h);
        Rect::new(x, y, x + w, y + h)
    } else {
        below
    };
    plate(b, key.child("plate"), rect, tokens, tokens.radius.get(c.tooltip_radius), scene_style::FloatingSurface::Hover, false);
    b.text(key, Point::new(rect.x0 + c.tooltip_pad_x, rect.y0 + c.tooltip_pad_y + shaped.ascent), &shaped, tokens.colour(c.overlay_ink).into());
}

pub fn style(tokens: &Tokens) -> app_details::details::battle::Style {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let metrics = app_details::details::battle_layout::Metrics {
        header: styles.frame.header_height,
        transport: c.battle_transport_height,
        land_pane: c.battle_pane_land_width,
        naval_pane: c.battle_pane_naval_width,
        narrow_at: c.battle_narrow_width,
        narrow_scale: c.battle_narrow_ratio,
        margin: c.battle_window_margin,
    };
    app_details::details::battle::Style { metrics, land: (c.battle_land_width, c.battle_land_height), naval: (c.battle_naval_width, c.battle_naval_height), motion: tokens.motion, rise: c.modal_in_offset, pulse_seconds: std::time::Duration::from_millis(u64::from(styles.frame.busy_period_ms)).as_secs_f64() }
}
