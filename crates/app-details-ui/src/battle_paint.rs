use app_base::access;
use app_details::details::battle::{
    BATTLE_TAB, BATTLE_TIME, BATTLE_WINDOW, CLOSE, DETAILS_TAB, HEADER, Hit, Laid, Local, Look, MAP_TAB, PAUSE, PLAY, Tab, hour_text, key,
};
use app_details::details::{land_battle, naval_battle};
use game_model::battle_link::BattleKind;
use scene_marks::{Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, SpaceRole, Tokens, TypeRole};

pub fn lay(look: &Look<'_>, size: (f32, f32), ppp: f32, tokens: &Tokens, text: &dyn TextMeasure) -> (scene_marks::Build, Laid) {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let ink = |role: ColourRole| -> Color { tokens.colour(role).into() };
    let held = look.held;
    let (w, h) = size;
    let header = HEADER * ppp;
    let pad = tokens.space.get(SpaceRole::Sm);
    let half_pad = f32::midpoint(pad, 0.0);
    let mut b = SceneBuilder::new();
    let mut hits = Vec::new();
    let mut nodes = Vec::new();
    let focus_ring = |b: &mut SceneBuilder, hit: Hit, rect: Rect| {
        if held.focus == Some(hit) {
            b.rect(Key::of(("battle focus", key(hit).0)), rect, &RectStyle::fill(Color::TRANSPARENT).stroke(c.focus_stroke, ink(ColourRole::FocusRing)));
        }
    };
    app_details::details::panel(&mut b, Key::of("battle panel"), Rect::new(0.0, 0.0, w, h), pad, c.control_stroke, tokens);
    b.rect(Key::of("battle header"), Rect::new(0.0, 0.0, w, header), &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let title_style = tokens.type_scale.get(TypeRole::BodyStrong);
    let label_style = tokens.type_scale.get(TypeRole::Label);
    let body_style = tokens.type_scale.get(TypeRole::Body);
    let close = Rect::new(w - header, 0.0, w, header);
    let tabs_right = close.x0 - pad;
    let tab_w = c.battle_tab_width;
    let tab_rects = [
        (Tab::Battle, Rect::new(tabs_right - (tab_w + tab_w + tab_w), half_pad, tabs_right - (tab_w + tab_w), header - half_pad)),
        (Tab::Map, Rect::new(tabs_right - (tab_w + tab_w), half_pad, tabs_right - tab_w, header - half_pad)),
        (Tab::Details, Rect::new(tabs_right - tab_w, half_pad, tabs_right, header - half_pad)),
    ];
    let title_room = (tab_rects[0].1.x0 - (pad + pad)).max(0.0);
    let clock_span = held.clock.as_ref().map(Local::span);
    let (display_title, span_text) = match held.kind {
        BattleKind::Land => (
            land_battle::header_title(held.land_course.course(), look.title),
            land_battle::header_span(held.land_course.course(), look.as_of, clock_span),
        ),
        BattleKind::Naval => (
            naval_battle::header_title(held.naval_detail.detail(), &held.sinking, look.title),
            naval_battle::header_span(held.naval_detail.detail(), &held.sinking, look.as_of, clock_span),
        ),
    };
    let has_dynamic = (held.kind == BattleKind::Land && held.land_course.course().is_some())
        || (held.kind == BattleKind::Naval && (held.naval_detail.detail().is_some() || held.sinking.summary().is_some()));
    let title_line = match &span_text {
        Some(span) if has_dynamic => format!("{display_title} · {span}"),
        _ => display_title.clone(),
    };
    let shaped = text.shape(&title_line, &title_style, Some(title_room));
    b.text(key(Hit::Title), Point::new(pad, widget_data::ctx::baseline(0.0, header, &shaped)), &shaped, ink(ColourRole::TextPrimary));
    nodes.push(access::Node { key: key(Hit::Title), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: display_title, value: span_text, bounds: Rect::new(0.0, 0.0, title_room, header) });
    hits.push((Rect::new(0.0, 0.0, tab_rects[0].1.x0, header), Hit::Title));
    for (tab, rect) in tab_rects {
        let on = held.tab == tab;
        b.rect(Key::of(("battle tab fill", tab as u8)), rect, &RectStyle::fill(ink(if on { ColourRole::FillControlHover } else { ColourRole::FillControl })).radius(half_pad));
        let name = match tab {
            Tab::Battle => BATTLE_TAB,
            Tab::Map => MAP_TAB,
            Tab::Details => DETAILS_TAB,
        };
        let shaped = text.shape(name, if on { &title_style } else { &body_style }, Some(rect.width()));
        b.text(key(Hit::Tab(tab)), Point::new(rect.x0 + f32::midpoint(rect.width() - shaped.width, 0.0), widget_data::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, ink(if on { ColourRole::TextPrimary } else { ColourRole::TextSecondary }));
        focus_ring(&mut b, Hit::Tab(tab), rect);
        hits.push((rect, Hit::Tab(tab)));
        nodes.push(access::Node { key: key(Hit::Tab(tab)), parent: None, role: egui::accesskit::Role::Tab, actionable: true, name: name.to_owned(), value: on.then(|| "selected".to_owned()), bounds: rect });
    }
    focus_ring(&mut b, Hit::Close, close);
    let cross = text.shape("×", &title_style, None);
    b.text(key(Hit::Close), Point::new(close.x0 + f32::midpoint(close.width() - cross.width, 0.0), widget_data::ctx::baseline(0.0, header, &cross)), &cross, ink(ColourRole::TextSecondary));
    hits.push((close, Hit::Close));
    nodes.push(access::Node { key: key(Hit::Close), parent: None, role: egui::accesskit::Role::Button, actionable: true, name: CLOSE.to_owned(), value: None, bounds: close });

    let transport = Rect::new(0.0, (h - c.battle_transport_height).max(header), w, h);
    let notes_line = Rect::new(0.0, (transport.y0 - c.battle_notes_height).max(header), w, transport.y0);
    let local_hour = held.clock.as_ref().map_or(look.as_of, Local::hour);
    let unlinked_sinking = held.showing_unlinked_sinking();
    let body_top = if !unlinked_sinking && notes_line.y0 > header + c.battle_sides_height + pad {
        let sides_rect = Rect::new(0.0, header + half_pad, w, header + half_pad + c.battle_sides_height);
        match held.kind {
            BattleKind::Land => land_battle::lay_sides(&mut b, sides_rect, &held.land_course, local_hour, look.as_of, clock_span, look.resolve_country, tokens, text, &mut nodes),
            BattleKind::Naval => naval_battle::lay_sides(&mut b, sides_rect, &held.naval_detail, local_hour, look.as_of, clock_span, look.resolve_country, tokens, text, &mut nodes),
        }
        sides_rect.y1 + half_pad
    } else {
        header
    };
    let body = Rect::new(0.0, body_top, w, notes_line.y0.max(body_top));
    let mut content_height = 0.0;
    let mut max_scroll = 0.0;
    if unlinked_sinking {
        let inner = body.inset(pad);
        b.rect(Key::of("battle body"), inner, &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half_pad));
        hits.push((body, Hit::Body));
        let laid = naval_battle::lay_unlinked_sinking(&mut b, inner, &held.sinking, held.scroll, look.resolve_country, tokens, text);
        content_height = laid.content_height;
        max_scroll = (laid.content_height - inner.height()).max(0.0);
        if let Some(retry) = laid.retry_rect {
            hits.push((retry, Hit::Retry));
        }
        nodes.extend(laid.nodes);
    } else if held.tab == Tab::Details {
        let inner = body.inset(pad);
        b.rect(Key::of("battle body"), inner, &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half_pad));
        hits.push((body, Hit::Body));
        match held.kind {
            BattleKind::Land => {
                let laid = land_battle::lay_details(&mut b, inner, &held.land_course, local_hour, look.as_of, clock_span, held.scroll, tokens, text);
                content_height = laid.content_height;
                max_scroll = (laid.content_height - inner.height()).max(0.0);
                if let Some(retry) = laid.retry_rect {
                    hits.push((retry, Hit::Retry));
                }
                nodes.extend(laid.nodes);
            }
            BattleKind::Naval => {
                let laid = naval_battle::lay_details(&mut b, inner, &held.naval_detail, &held.sinking, local_hour, look.as_of, clock_span, held.scroll, tokens, text);
                content_height = laid.content_height;
                max_scroll = (laid.content_height - inner.height()).max(0.0);
                if let Some(retry) = laid.retry_rect {
                    hits.push((retry, Hit::Retry));
                }
                nodes.extend(laid.nodes);
            }
        }
    } else {
        if !look.picture {
            b.rect(Key::of("battle body"), body.inset(pad), &RectStyle::fill(ink(ColourRole::SurfaceCanvas)).radius(half_pad));
        }
        let note = look.note.map(str::to_owned);
        if let Some(note) = &note {
            let shaped = text.shape(note, &body_style, Some((body.width() - (pad + pad + pad + pad)).max(0.0)));
            b.text(key(Hit::Body).child("note"), Point::new(body.x0 + f32::midpoint(body.width() - shaped.width, 0.0), widget_data::ctx::baseline(body.y0, body.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
        }
        hits.push((body, Hit::Body));
        nodes.push(access::Node { key: key(Hit::Body), parent: None, role: egui::accesskit::Role::Group, actionable: false, name: BATTLE_WINDOW.to_owned(), value: note, bounds: body });
    }
    if unlinked_sinking {
        let line = "Recorded Sinking Facts".to_owned();
        let shaped = text.shape(&line, &label_style, Some((w - (pad + pad)).max(0.0)));
        b.text(key(Hit::Notes), Point::new(pad, widget_data::ctx::baseline(notes_line.y0, notes_line.height(), &shaped)), &shaped, ink(ColourRole::TextTertiary));
        nodes.push(access::Node { key: key(Hit::Notes), parent: None, role: egui::accesskit::Role::Label, actionable: false, name: line, value: None, bounds: notes_line });
        hits.push((notes_line, Hit::Notes));
    } else if let (Some(hover), true, false) = (&held.hover, look.picture, held.tab == Tab::Details) {
        let tip = [hover.label.as_deref(), hover.detail.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" — ");
        let shaped = text.shape(&tip, &label_style, Some((w - (pad + pad)).max(0.0)));
        b.text(Key::of("battle hover"), Point::new(pad, widget_data::ctx::baseline(notes_line.y0, notes_line.height(), &shaped)), &shaped, ink(ColourRole::TextPrimary));
    }

    b.rect(Key::of("battle transport"), transport, &RectStyle::fill(ink(ColourRole::FillControl)).radius(pad));
    let play = Rect::new(pad, transport.y0 + half_pad, pad + transport.height() - pad, transport.y1 - half_pad);
    let playing = held.clock.as_ref().is_some_and(Local::playing);
    let playable = held.clock.as_ref().is_some_and(|clock| clock.span().last > clock.span().first);
    let glyph = text.shape(if playing { "❚❚" } else { "▶" }, &title_style, None);
    b.text(key(Hit::Play), Point::new(play.x0 + f32::midpoint(play.width() - glyph.width, 0.0), widget_data::ctx::baseline(play.y0, play.height(), &glyph)), &glyph, ink(if playable { ColourRole::TextPrimary } else { ColourRole::TextTertiary }));
    focus_ring(&mut b, Hit::Play, play);
    hits.push((play, Hit::Play));
    nodes.push(access::Node { key: key(Hit::Play), parent: None, role: egui::accesskit::Role::Button, actionable: playable, name: if playing { PAUSE } else { PLAY }.to_owned(), value: None, bounds: play });
    let mut track = Rect::new(play.x1 + pad, transport.y0, w - pad, transport.y1);
    if let Some(clock) = &held.clock {
        let date = hour_text(clock.hour(), &held.gaps);
        let shaped = text.shape(&date, &body_style, None);
        b.text(Key::of("battle date"), Point::new(track.x0, widget_data::ctx::baseline(transport.y0, transport.height(), &shaped)), &shaped, ink(ColourRole::TextPrimary));
        let first = text.shape(&widget_data::date::format_day(clock.span().first), &label_style, None);
        let last = text.shape(&widget_data::date::format_day(clock.span().last), &label_style, None);
        let left = track.x0 + shaped.width + pad + pad;
        b.text(Key::of("battle first day"), Point::new(left, widget_data::ctx::baseline(transport.y0, transport.height(), &first)), &first, ink(ColourRole::TextSecondary));
        b.text(Key::of("battle last day"), Point::new(track.x1 - last.width, widget_data::ctx::baseline(transport.y0, transport.height(), &last)), &last, ink(ColourRole::TextSecondary));
        track = Rect::new(left + first.width + pad, transport.y0, track.x1 - last.width - pad, transport.y1);
        let mid = f32::midpoint(track.y0, track.y1);
        let stroke = c.control_stroke;
        let line = Rect::new(track.x0, mid - stroke, track.x1.max(track.x0), mid + stroke);
        b.rect(Key::of("battle track"), line, &RectStyle::fill(ink(ColourRole::HairlineStrong)));
        let span = clock.span();
        let length = f64::from((span.last - span.first).max(1));
        let x_of = |hour: f64| track.x0 + ((hour - f64::from(span.first)) / length).clamp(0.0, 1.0) as f32 * track.width();
        let gap_half = c.battle_gap_band_half;
        for (at, gap) in held.gaps.iter().enumerate() {
            let x0 = x_of(f64::from(gap.first) - 0.5);
            let x1 = x_of(f64::from(gap.last) + 0.5);
            b.rect(Key::of(("battle gap", at)), Rect::new(x0, mid - gap_half, x1.max(x0 + stroke), mid + gap_half), &RectStyle::fill(ink(ColourRole::TextTertiary).with_alpha(c.disabled_opacity)));
        }
        let knob_x = if span.last > span.first { x_of(clock.position()) } else { track.x1 };
        let knob_r = c.battle_knob_radius;
        b.rect(Key::of("battle fill"), Rect::new(track.x0, mid - stroke, knob_x, mid + stroke), &RectStyle::fill(ink(ColourRole::FocusRing)));
        b.rect(Key::of("battle knob"), Rect::new(knob_x - knob_r, mid - knob_r, knob_x + knob_r, mid + knob_r), &RectStyle::fill(ink(ColourRole::TextPrimary)).radius(knob_r));
        focus_ring(&mut b, Hit::Scrub, track);
        hits.push((track, Hit::Scrub));
        nodes.push(access::Node { key: key(Hit::Scrub), parent: None, role: egui::accesskit::Role::Slider, actionable: playable, name: BATTLE_TIME.to_owned(), value: Some(date), bounds: track });
    } else {
        let why = held.battle_note().unwrap_or_default();
        let shaped = text.shape(&why, &label_style, Some(track.width().max(0.0)));
        b.text(Key::of("battle unplayable"), Point::new(track.x0, widget_data::ctx::baseline(transport.y0, transport.height(), &shaped)), &shaped, ink(ColourRole::TextSecondary));
    }
    (b.finish(), Laid { hits, nodes, body, track, content_height, max_scroll })
}

