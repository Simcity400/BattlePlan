use app_base::access;
use app_details::details::battle::{
    ATTACKER_WON, BATTLE_TIME, BATTLE_WINDOW, CLOSE, DEFENDER_WON, DETAILS_TAB, HIDE_PANEL, Hit, Laid, Local, Look, MAP_TAB, PAUSE, PLAY, SHOW_PANEL, Side, hour_text, key,
};
use app_details::details::battle_layout::Form;
use app_details::details::{battle_pane, land_battle, naval_battle};
use game_model::battle_link::BattleKind;
use game_model::land_battle::ResultAt;
use game_model::naval_battle::NavalResultAt;
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, GlassSurface, Tokens, TypeRole};
use widget_core::icons::{self, Icon};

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

fn sides(tokens: &Tokens) -> [Color; 2] {
    let a = tokens.series.slot(0).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Accent).into());
    let d = tokens.series.slot(1).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Negative).into());
    [a, d]
}

pub fn plate(b: &mut SceneBuilder, key: Key, rect: Rect, tokens: &Tokens, radius: f32, elevated: bool) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let mut material = tokens.material(GlassSurface::Overlay);
    material.tint = tokens.colour(c.overlay_plate);
    material.flat_tint = material.tint;
    material.edge = tokens.colour(c.overlay_edge);
    material.highlight = tokens.colour(c.overlay_highlight);
    material.radius = radius;
    if elevated {
        material.shadow = tokens.elevation.get(c.modal_elevation);
    }
    b.glass_surface(key, rect, &material);
}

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
        return (b.finish(), Laid { hits, nodes, pane: None, track: Rect::new(0.0, 0.0, 0.0, 0.0), content_height: 0.0, max_scroll: 0.0, wants });
    };
    let full = arranged.form == Form::Narrow;
    let radius = if full { 0.0 } else { tokens.radius.get(c.overlay_radius) };
    plate(&mut b, Key::of("battle plate"), Rect::new(0.0, 0.0, w, h), tokens, radius, !full);
    let shape = |s: &str, role: TypeRole, room: Option<f32>| text.shape(s, &tokens.type_scale.get(role), room);
    let focus_ring = |b: &mut SceneBuilder, hit: Hit, rect: Rect| {
        if held.focus == Some(hit) {
            b.rect(Key::of(("battle focus", key(hit).0)), rect, &RectStyle::fill(Color::TRANSPARENT).radius(tokens.radius.get(c.control_radius)).stroke(c.focus_stroke, ink(c.focus_line)));
        }
    };
    let hovered = |rect: Rect| held.pane_pointer.is_some_and(|[x, y]| x >= rect.x0 && x < rect.x1 && y >= rect.y0 && y < rect.y1);
    let hour = held.shown_hour().unwrap_or(look.as_of);

    // Header: the dashboard widget header's size and parts.
    let header = arranged.header;
    let rule = c.control_stroke;
    b.rect(Key::of("battle header rule"), Rect::new(0.0, header.y1 - rule, w, header.y1), &RectStyle::fill(ink(ColourRole::HairlineStrong)));
    hits.push((Rect::new(0.0, 0.0, w, header.y1), Hit::Title));
    let control = f.control_height;
    let cy = (header.height() - control) / 2.0;
    let mut right = w - f.header_pad_right;
    let close = Rect::new(right - control, cy, right, cy + control);
    let button = |b: &mut SceneBuilder, hit: Hit, rect: Rect, icon: Icon, on: bool| {
        let band = if on { Some(c.button_press_band) } else if hovered(rect) { Some(c.button_hover_band) } else { None };
        if let Some(band) = band {
            b.rect(key(hit).child("band"), rect, &RectStyle::fill(ink(band)).radius(tokens.radius.get(c.control_radius)));
        }
        let glyph = f.icon_size;
        let inner = Rect::new(rect.x0 + (rect.width() - glyph) / 2.0, rect.y0 + (rect.height() - glyph) / 2.0, rect.x0 + (rect.width() + glyph) / 2.0, rect.y0 + (rect.height() + glyph) / 2.0);
        icons::paint(b, key(hit), inner, icon, ink(ColourRole::TextSecondary));
    };
    button(&mut b, Hit::Close, close, Icon::Close, false);
    focus_ring(&mut b, Hit::Close, close);
    hits.push((close, Hit::Close));
    nodes.push(access::Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close });
    right = close.x0 - f.control_gap;
    let panel = Rect::new(right - control, cy, right, cy + control);
    button(&mut b, Hit::Panel, panel, Icon::Sidebar, !held.collapsed);
    focus_ring(&mut b, Hit::Panel, panel);
    hits.push((panel, Hit::Panel));
    let panel_name = if held.collapsed { SHOW_PANEL } else { HIDE_PANEL };
    nodes.push(access::Node { key: key(Hit::Panel), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: panel_name.to_owned(), value: None, bounds: panel });
    right = panel.x0 - f.control_gap;
    let map_held = look.map_note;
    let side = if map_held.is_some() { Side::Details } else { held.side };
    if !held.collapsed {
        let labels = [(Side::Details, DETAILS_TAB), (Side::Map, MAP_TAB)];
        let seg_h = control - c.tab_track_pad * 2.0;
        let widths: Vec<f32> = labels.iter().map(|(_, label)| shape(label, c.tab_font, None).width + c.tab_pad_x * 2.0).collect();
        let total = widths.iter().sum::<f32>() + c.tab_gap + c.tab_track_pad * 2.0;
        let track = Rect::new(right - total, cy, right, cy + control);
        let chip = tokens.radius.get(c.chip_radius);
        b.rect(Key::of("battle side track"), track, &RectStyle::fill(ink(c.tab_track_band)).radius(chip));
        let mut x = track.x0 + c.tab_track_pad;
        for ((which, label), width) in labels.into_iter().zip(widths) {
            let rect = Rect::new(x, track.y0 + c.tab_track_pad, x + width, track.y0 + c.tab_track_pad + seg_h);
            let on = side == which;
            let held_back = which == Side::Map && map_held.is_some();
            if on {
                b.rect(Key::of(("battle side band", which as u8)), rect, &RectStyle::fill(ink(c.tab_selected_band)).radius(chip));
            } else if hovered(rect) && !held_back {
                b.rect(Key::of(("battle side band", which as u8)), rect, &RectStyle::fill(ink(c.row_hover_band)).radius(chip));
            }
            let shaped = shape(label, c.tab_font, None);
            let colour = if on { ink(c.tab_selected_ink) } else if held_back { ink(c.tab_ink).with_alpha(c.disabled_opacity) } else { ink(c.tab_ink) };
            b.text(key(Hit::Side(which)), Point::new(rect.x0 + (rect.width() - shaped.width) / 2.0, widget_data::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, colour);
            focus_ring(&mut b, Hit::Side(which), rect);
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
        let width = c.tab_pad_x * 2.0 + dot + c.battle_dot_size + shaped.width;
        let rect = Rect::new(right - width, cy, right, cy + control);
        let pill = tokens.radius.get(c.round_radius);
        b.rect(Key::of("battle result band"), rect, &RectStyle::fill(ink(c.button_band)).radius(pill).stroke(c.control_stroke, ink(c.control_line)));
        let dx = rect.x0 + c.tab_pad_x;
        b.rect(Key::of("battle result dot"), Rect::new(dx, rect.y0 + (control - dot) / 2.0, dx + dot, rect.y0 + (control + dot) / 2.0), &RectStyle::fill(sides(tokens)[chip.side]).radius(dot / 2.0));
        b.text(key(Hit::Result), Point::new(dx + dot + c.battle_dot_size, widget_data::ctx::baseline(rect.y0, control, &shaped)), &shaped, ink(ColourRole::TextPrimary));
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
    icons::paint(&mut b, Key::of("battle header icon"), Rect::new(x, (header.height() - glyph) / 2.0, x + glyph, (header.height() + glyph) / 2.0), icon, ink(ColourRole::TextSecondary));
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
    b.text(key(Hit::Title), Point::new(x, widget_data::ctx::baseline(0.0, header.height(), &title_shaped)), &title_shaped, ink(f.title_ink));
    nodes.push(access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: title, value: (!summary.is_empty()).then(|| summary.clone()), bounds: Rect::new(0.0, 0.0, right, header.y1) });
    let sx = x + title_shaped.width + f.title_gap;
    if !summary.is_empty() && sx < right {
        let shaped = shape(&summary, f.summary_font, Some(right - sx));
        b.text(Key::of("battle header summary"), Point::new(sx, widget_data::ctx::baseline(0.0, header.height(), &shaped)), &shaped, ink(f.summary_ink));
    }

    // The game's window, drawn by the viewer over this rect; nothing of ours sits on it.
    let game = arranged.game;
    b.rect(Key::of("battle game ground"), Rect::new(0.0, header.y1, w, arranged.transport.y0), &RectStyle::fill(ink(ColourRole::SurfaceCanvas)));
    if let Some(backdrop) = &held.backdrop {
        for (at, (tile, art)) in backdrop.tiles.iter().enumerate() {
            let rect = Rect::new(game.x0 + tile.x0, game.y0 + tile.y0, game.x0 + tile.x1, game.y0 + tile.y1);
            b.art(Key::of(("battle backdrop", at as u32)), rect, *art, 0.0, Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX));
        }
    }
    hits.push((game, Hit::Game));
    let note = held.battle_note().filter(|_| !look.picture);
    if let Some(note) = &note {
        let shaped = shape(note, TypeRole::Body, Some(game.width() - f.header_pad_left * 2.0));
        b.text(Key::of("battle game note"), Point::new(game.x0 + (game.width() - shaped.width) / 2.0, widget_data::ctx::baseline(game.y0, game.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    nodes.push(access::Node { key: key(Hit::Game), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: BATTLE_WINDOW.to_owned(), value: note, bounds: game });

    // The pane: Details or the campaign map.
    let mut content_height = 0.0;
    let mut max_scroll = 0.0;
    let pane = arranged.pane;
    if let Some(pane) = pane {
        b.rect(Key::of("battle pane ground"), pane, &RectStyle::fill(ink(ColourRole::GlassPanelFlat)));
        let edge = if arranged.stacked { Rect::new(pane.x0, pane.y0, pane.x1, pane.y0 + rule) } else { Rect::new(pane.x0, pane.y0, pane.x0 + rule, pane.y1) };
        b.rect(Key::of("battle pane edge"), edge, &RectStyle::fill(ink(ColourRole::Hairline)));
        if held.showing_unlinked_sinking() {
            let resolve = |slot: u32| (look.countries)(slot).map(|country| country.name);
            let laid = naval_battle::lay_unlinked_sinking(&mut b, pane, &held.sinking, held.scroll, &resolve, tokens, text);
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
            wants.extend(out.wants);
        } else {
            hits.push((pane, Hit::Body));
            nodes.push(access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: MAP_TAB.to_owned(), value: None, bounds: pane });
        }
    }

    // Transport across the bottom.
    let transport = arranged.transport;
    b.rect(Key::of("battle transport rule"), Rect::new(0.0, transport.y0, w, transport.y0 + rule), &RectStyle::fill(ink(ColourRole::Hairline)));
    let play_w = c.battle_play_width;
    let play = Rect::new(f.header_pad_left, transport.y0 + (transport.height() - play_w) / 2.0, f.header_pad_left + play_w, transport.y0 + (transport.height() + play_w) / 2.0);
    let playing = held.clock.as_ref().is_some_and(Local::playing);
    let playable = held.clock.as_ref().is_some_and(|clock| clock.span().last > clock.span().first);
    b.rect(Key::of("battle play band"), play, &RectStyle::fill(ink(if playable { c.primary_band } else { c.button_band })).radius(play_w / 2.0));
    let glyph_r = Rect::new(play.x0 + play_w * 0.3, play.y0 + play_w * 0.3, play.x1 - play_w * 0.3, play.y1 - play_w * 0.3);
    icons::paint(&mut b, key(Hit::Play), glyph_r, if playing { Icon::Pause } else { Icon::Play }, ink(if playable { c.primary_ink } else { ColourRole::TextTertiary }));
    focus_ring(&mut b, Hit::Play, play);
    hits.push((play, Hit::Play));
    nodes.push(access::Node { key: key(Hit::Play), parent: None, role: egui::accesskit::Role::Button, actionable: playable, name: if playing { PAUSE } else { PLAY }.to_owned(), value: None, bounds: play });
    let mut track = Rect::new(play.x1 + f.title_gap * 1.5, transport.y0, w - f.header_pad_left, transport.y1);
    if let Some(clock) = &held.clock {
        let date = hour_text(clock.hour(), &held.gaps);
        let date_shaped = shape(&date, TypeRole::FigureStrong, None);
        let span = clock.span();
        if full {
            track = Rect::new(track.x0 + c.battle_knob_radius, transport.y0 + transport.height() * 0.45, track.x1 - c.battle_knob_radius, transport.y1);
        } else {
            b.text(Key::of("battle date"), Point::new(track.x0, widget_data::ctx::baseline(transport.y0, transport.height(), &date_shaped)), &date_shaped, ink(ColourRole::TextPrimary));
            let first = shape(&widget_data::date::format_day(span.first), TypeRole::Label, None);
            let last = shape(&widget_data::date::format_day(span.last), TypeRole::Label, None);
            let left = track.x0 + date_shaped.width.max(c.battle_date_width) + f.title_gap;
            b.text(Key::of("battle first day"), Point::new(left, widget_data::ctx::baseline(transport.y0, transport.height(), &first)), &first, ink(ColourRole::TextTertiary));
            b.text(Key::of("battle last day"), Point::new(track.x1 - last.width, widget_data::ctx::baseline(transport.y0, transport.height(), &last)), &last, ink(ColourRole::TextTertiary));
            track = Rect::new(left + first.width + f.title_gap + c.battle_knob_radius, transport.y0, track.x1 - last.width - f.title_gap - c.battle_knob_radius, transport.y1);
        }
        let mid = (track.y0 + track.y1) / 2.0;
        let rail = c.battle_rail_height;
        b.rect(Key::of("battle rail"), Rect::new(track.x0, mid - rail / 2.0, track.x1.max(track.x0), mid + rail / 2.0), &RectStyle::fill(ink(ColourRole::FillControl)).radius(rail / 2.0));
        let length = f64::from((span.last - span.first).max(1));
        let x_of = |hour: f64| track.x0 + ((hour - f64::from(span.first)) / length).clamp(0.0, 1.0) as f32 * track.width();
        for (at, gap) in held.gaps.iter().enumerate() {
            let x0 = x_of(f64::from(gap.first) - 0.5);
            let x1 = x_of(f64::from(gap.last) + 0.5);
            b.rect(Key::of(("battle gap", at)), Rect::new(x0, mid - c.battle_gap_band_half, x1.max(x0 + rule), mid + c.battle_gap_band_half), &RectStyle::fill(ink(ColourRole::TextTertiary).with_alpha(c.disabled_opacity)));
        }
        let knob_x = if span.last > span.first { x_of(clock.position()) } else { track.x1 };
        b.rect(Key::of("battle fill"), Rect::new(track.x0, mid - rail / 2.0, knob_x, mid + rail / 2.0), &RectStyle::fill(ink(ColourRole::Accent)).radius(rail / 2.0));
        let knob = c.battle_knob_radius;
        b.rect(Key::of("battle knob"), Rect::new(knob_x - knob, mid - knob, knob_x + knob, mid + knob), &RectStyle::fill(Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX)).radius(knob).stroke(rule, ink(c.control_line)));
        if full {
            let x = (knob_x - date_shaped.width / 2.0).clamp(play.x1 + f.title_gap, w - f.header_pad_left - date_shaped.width);
            b.text(Key::of("battle date"), Point::new(x, widget_data::ctx::baseline(transport.y0, transport.height() * 0.5, &date_shaped)), &date_shaped, ink(ColourRole::TextPrimary));
        }
        let scrub = Rect::new(track.x0 - knob, transport.y0, track.x1 + knob, transport.y1);
        focus_ring(&mut b, Hit::Scrub, scrub);
        hits.push((scrub, Hit::Scrub));
        nodes.push(access::Node { key: key(Hit::Scrub), parent: None, role: egui::accesskit::Role::Slider, actionable: playable, name: BATTLE_TIME.to_owned(), value: Some(date), bounds: scrub });
    } else {
        let why = held.battle_note().unwrap_or_default();
        let shaped = shape(&why, TypeRole::Label, Some(track.width().max(0.0)));
        b.text(Key::of("battle unplayable"), Point::new(track.x0, widget_data::ctx::baseline(transport.y0, transport.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    let track = Rect::new(track.x0, transport.y0, track.x1, transport.y1);
    (b.finish(), Laid { hits, nodes, pane, track, content_height, max_scroll, wants })
}

fn tooltip(b: &mut SceneBuilder, key: Key, label: &str, anchor: Rect, (width, game): (f32, Rect), tokens: &Tokens, text: &dyn TextMeasure) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let shaped = text.shape(label, &tokens.type_scale.get(c.tooltip_font), Some(c.tooltip_max_width));
    let w = shaped.width + c.tooltip_pad_x * 2.0;
    let h = shaped.ascent + shaped.descent + c.tooltip_pad_y * 2.0;
    let x = (anchor.x0 + (anchor.width() - w) / 2.0).clamp(0.0, (width - w).max(0.0));
    let y = anchor.y1 + c.tooltip_offset;
    let below = Rect::new(x, y, x + w, y + h);
    let over_game = below.x1 > game.x0 && below.x0 < game.x1 && below.y1 > game.y0 && below.y0 < game.y1;
    let rect = if over_game {
        let x = (anchor.x0 - c.tooltip_offset - w).max(0.0);
        let y = anchor.y0 + (anchor.height() - h) / 2.0;
        Rect::new(x, y, x + w, y + h)
    } else {
        below
    };
    plate(b, key.child("plate"), rect, tokens, tokens.radius.get(c.tooltip_radius), false);
    b.text(key, Point::new(rect.x0 + c.tooltip_pad_x, rect.y0 + c.tooltip_pad_y + shaped.ascent), &shaped, tokens.colour(c.overlay_ink).into());
}
