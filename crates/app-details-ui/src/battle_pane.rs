use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_model::battle_link::BattleKind;
use game_model::land_battle::{Figure, LandBattleCourse, ResultAt};
use game_model::naval_battle::{NavalBattleDetail, NavalResultAt};
use native_naval::battle_ships::{LANES, Ship};
use scene_marks::{Area, AreaPaint, ArtSize, ClipId, Color, Hatch, Key, Point, RampId, Rect, RectStyle, SceneBuilder, ShapedText, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, Tokens, TypeRole};
use views::lanes::Swatch;
use widget_data::art::ArtAtlas;

use app_details::details::battle::{Country, Held, Hit, Section};
use app_details::details::battle_rows::BattleRows;
use app_details::details::land_battle::CourseState;
use app_details::details::naval_battle::DetailState;
use app_details::missing::BLANK_VALUE;
use app_details::details::battle_pane::*;
use crate::parts::{Align, half, twice};

pub struct Input<'a> {
    pub held: &'a Held,
    pub hour: i32,
    pub as_of: i32,
    pub countries: &'a dyn Fn(u32) -> Option<Country>,
    pub art: &'a dyn ArtAtlas,
}

pub struct Out {
    pub content_height: f32,
    pub hits: Vec<(Rect, Hit)>,
    pub nodes: Vec<app_kit::access::Node>,
    pub controls: Vec<app_kit::access::Control>,
    pub wants: Vec<(Arc<str>, ArtSize)>,
    pub folds: Vec<(Section, f32)>,
}

#[derive(Clone)]
enum Line {
    Pair(String, String),
    Side(usize, String, String),
    Country(String, Option<Arc<str>>),
    Bar { label: String, value: String, share: f32, colour: Color, icon: Option<Icon> },
    Rule,
    Heading(String),
}

#[derive(Clone)]
struct Card {
    anchor: Rect,
    icon: Option<Icon>,
    title: String,
    subtitle: Option<(String, Color)>,
    lines: Vec<Line>,
}

#[derive(Clone, PartialEq)]
struct Icon {
    handle: Arc<str>,
    width: f32,
    height: f32,
    tinted: bool,
}

struct Pen<'a, 'b> {
    b: &'a mut SceneBuilder,
    tokens: &'b Tokens,
    text: &'b dyn TextMeasure,
    art: &'b dyn ArtAtlas,
    c: &'b ChromeStyle,
    stack_opacity: f32,
    stack_edge: f32,
    x0: f32,
    x1: f32,
    y: f32,
    view: Rect,
    pointer: Option<Spot>,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<app_kit::access::Node>,
    wants: Vec<(Arc<str>, ArtSize)>,
    card: Option<Card>,
    sides: Sides<Color>,
    overflow: Option<Section>,
    expanded: &'b BTreeSet<(Section, u8)>,
    menu: Option<Overflow>,
    kit: crate::parts::Kit<'b>,
    states: Vec<app_kit::access::Control>,
    clip: ClipId,
    shares: &'b BTreeMap<Section, f32>,
    heights: &'b BTreeMap<Section, f32>,
    folding: Option<(Section, f32, f32)>,
    measured: Vec<(Section, f32)>,
    phase: f32,
}

struct Overflow {
    section: Section,
    anchor: Rect,
    items: Vec<(u8, String)>,
    chosen: u8,
}









impl Pen<'_, '_> {
    fn ink(&self, role: ColourRole) -> Color {
        self.tokens.colour(role).into()
    }

    fn shape(&self, text: &str, role: TypeRole, room: Option<f32>) -> ShapedText {
        self.text.shape(text, &self.tokens.type_scale.get(role), room)
    }

    fn width(&self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }

    fn visible(&self, top: f32, bottom: f32) -> bool {
        bottom > self.view.y0 && top < self.view.y1
    }

    fn put(&mut self, key: Key, text: &str, role: TypeRole, ink: ColourRole, x: f32, top: f32, height: f32, align: Align, room: Option<f32>) -> f32 {
        let shaped = self.shape(text, role, room);
        let x = x - align.of(shaped.width);
        if self.visible(top, top + height) {
            let colour = self.ink(ink);
            self.b.text(key, Point::new(x, widget_core::ctx::baseline(top, height, &shaped)), &shaped, colour);
        }
        shaped.width
    }

    fn rule(&mut self, key: Key, y: f32) {
        let stroke = self.c.control_stroke;
        if self.visible(y - stroke, y + stroke) {
            let colour = self.ink(ColourRole::Hairline);
            self.b.rect(key, Rect::new(self.x0, y, self.x1, y + stroke), &RectStyle::fill(colour));
        }
    }

    fn bar(&mut self, key: Key, rect: Rect, share: f32, colour: Color, from_right: bool) {
        if !self.visible(rect.y0, rect.y1) {
            return;
        }
        let radius = half(rect.height());
        let track = self.ink(ColourRole::FillControl);
        self.b.rect(key.child("track"), rect, &RectStyle::fill(track).radius(radius));
        let filled = rect.width() * share.clamp(0.0, 1.0);
        if filled > 0.0 {
            let fill = if from_right { Rect::new(rect.x1 - filled, rect.y0, rect.x1, rect.y1) } else { Rect::new(rect.x0, rect.y0, rect.x0 + filled, rect.y1) };
            self.b.rect(key.child("fill"), fill, &RectStyle::fill(colour).radius(radius));
        }
    }

    fn icon(&mut self, key: Key, icon: &Icon, x: f32, top: f32, height: f32) {
        let rect = Rect::new(x, top + half(height - icon.height), x + icon.width, top + half(height + icon.height));
        if !self.visible(rect.y0, rect.y1) {
            return;
        }
        let size = widget_data::art::pixels(rect);
        let rect = widget_data::art::snapped(rect);
        let tint = if icon.tinted { self.ink(ColourRole::TextPrimary) } else { Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX) };
        if let Some(id) = self.art.sprite(&icon.handle, size) {
            self.b.art(key, rect, id, 0.0, tint);
        }
        if !self.art.settled(&icon.handle, size) {
            self.wants.push((Arc::clone(&icon.handle), size));
        }
    }

    fn hovered(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|[x, y]| x >= rect.x0 && x < rect.x1 && y >= rect.y0 && y < rect.y1 && y >= self.view.y0 && y < self.view.y1)
    }

    fn node(&mut self, key: Key, role: egui::accesskit::Role, name: &str, value: Option<String>, bounds: Rect) {
        self.nodes.push(app_kit::access::Node { key, parent: None, role, actionable: matches!(role, egui::accesskit::Role::Button | egui::accesskit::Role::Tab), name: name.to_owned(), value, bounds });
    }

    fn row(&mut self, key: Key, label: &str, values: Sides<String>) {
        let height = self.c.battle_row_height;
        let top = self.y;
        let room = half((self.width() - self.c.battle_row_label_width).max(0.0));
        let left = self.put(key.child("a"), &values[0], self.c.battle_row_font, ColourRole::TextPrimary, self.x0, top, height, Align::Start, Some(room));
        let right = self.put(key.child("b"), &values[1], self.c.battle_row_font, ColourRole::TextPrimary, self.x1, top, height, Align::End, Some(room));
        let label_room = (self.width() - twice(left.max(right) + self.c.battle_tile_gap)).max(0.0);
        self.put(key.child("l"), label, TypeRole::Body, ColourRole::TextSecondary, half(self.x0 + self.x1), top, height, Align::Middle, Some(label_room));
        let bounds = Rect::new(self.x0, top, self.x1, top + height);
        self.node(key, egui::accesskit::Role::Row, label, Some(format!("{ATTACKER} {}, {DEFENDER} {}", values[0], values[1])), bounds);
        self.y += height;
    }

    fn end_fold(&mut self) {
        if let Some((section, top, share)) = self.folding.take() {
            let full = (self.y - top).max(0.0);
            self.measured.push((section, full));
            if share < 1.0 {
                self.y = top + full * share;
                self.b.set_clip(self.clip);
            }
        }
    }

    fn fold(&mut self, section: Section, title: &str, count: Option<String>, segments: Option<(&[String], u8)>, open: bool) -> bool {
        debug_assert_eq!(segments.map_or(0, |(labels, _)| labels.len()), section.choices().len());
        self.end_fold();
        let height = self.c.battle_fold_height;
        let top = self.y;
        self.rule(Key::of(("battle fold rule", section as u8)), top);
        let mid_h = height;
        let title = match segments {
            Some((labels, chosen)) if !open => labels.get(usize::from(chosen)).map_or(title, String::as_str),
            _ => title,
        };
        let start = if let Some((labels, chosen)) = segments.filter(|_| open) {
            self.segments(section, labels, chosen, top, mid_h)
        } else {
            let w = self.put(Key::of(("battle fold title", section as u8)), title, self.c.battle_fold_font, ColourRole::TextPrimary, self.x0, top, mid_h, Align::Start, None);
            if let Some(count) = &count {
                let x = self.x0 + w + self.c.battle_dot_size;
                self.put(Key::of(("battle fold count", section as u8)), count, TypeRole::Data, ColourRole::TextTertiary, x, top, mid_h, Align::Start, None);
            }
            self.x0
        };
        let chevron = self.c.battle_chevron_size;
        let chev = Rect::new(self.x1 - chevron, top + half(mid_h - chevron), self.x1, top + half(mid_h + chevron));
        if self.visible(chev.y0, chev.y1) {
            let colour = self.ink(ColourRole::TextTertiary);
            let icon = if open { widget_core::icons::Icon::ChevronDown } else { widget_core::icons::Icon::ChevronRight };
            widget_core::icons::draw_marks(self.b, Key::of(("battle fold chevron", section as u8)), chev, icon, colour);
        }
        let toggle = Rect::new(start.max(self.x0), top, self.x1, top + height);
        if self.hovered(toggle) {
            let band = self.ink(self.c.row_hover_band);
            self.b.rect(Key::of(("battle fold hover", section as u8)), toggle, &RectStyle::fill(band).radius(self.tokens.radius.get(self.c.control_radius)));
        }
        self.hits.push((toggle, Hit::Fold(section)));
        self.node(app_details::details::battle::key(Hit::Fold(section)), egui::accesskit::Role::Button, title, Some(if open { "Open".into() } else { "Closed".into() }), toggle);
        self.y += height;
        let share = self.shares.get(&section).copied().unwrap_or(if open { 1.0 } else { 0.0 });
        if share <= 0.0 {
            return false;
        }
        if share < 1.0 {
            let full = self.heights.get(&section).copied().unwrap_or(0.0);
            let y1 = (self.y + full * share).min(self.view.y1).max(self.y.max(self.view.y0));
            let band = Rect::new(self.view.x0, self.y.max(self.view.y0), self.view.x1, y1);
            let clip = self.b.clip(band);
            self.b.set_clip(clip);
        }
        self.folding = Some((section, self.y, share));
        true
    }

    fn segments(&mut self, section: Section, labels: &[String], chosen: u8, top: f32, height: f32) -> f32 {
        let c = self.c;
        let h = c.tab_height.min(height - twice(c.tab_track_pad));
        let pad = c.tab_track_pad;
        let widths: Vec<f32> = labels.iter().map(|label| self.shape(label, c.tab_font, None).width + twice(c.tab_pad_x)).collect();
        let room = (self.width() - c.battle_chevron_size - twice(c.battle_dot_size) - twice(pad)).max(0.0);
        let span = |count: usize| widths[..count].iter().sum::<f32>() + c.tab_gap * count.saturating_sub(1) as f32;
        let tail_label = |kept: usize| if usize::from(chosen) >= kept { labels[usize::from(chosen)].clone() } else { MORE.to_owned() };
        let tail_width = |pen: &Self, label: &str| pen.shape(label, c.tab_font, None).width + twice(c.tab_pad_x) + c.battle_chevron_size;
        let mut kept = labels.len();
        if span(kept) > room {
            kept = (1..labels.len()).rev().find(|&k| span(k) + c.tab_gap + tail_width(&*self, &tail_label(k)) <= room).unwrap_or(0);
        }
        let tail = (kept < labels.len()).then(|| tail_label(kept));
        let tail_w = tail.as_ref().map_or(0.0, |label| tail_width(&*self, label));
        let joins = if tail.is_some() && kept > 0 { c.tab_gap } else { 0.0 };
        let total = span(kept) + joins + tail_w;
        let track = Rect::new(self.x0, top + half(height - h) - pad, self.x0 + total + twice(pad), top + half(height + h) + pad);
        let kit = self.kit;
        if self.visible(track.y0, track.y1) {
            kit.track(self.b, Key::of(("battle seg track", section as u8)), track);
        }
        let mut x = track.x0 + pad;
        for (at, label) in labels.iter().enumerate().take(kept) {
            let w = widths[at];
            let rect = Rect::new(x, track.y0 + pad, x + w, track.y1 - pad);
            let on = at as u8 == chosen;
            let hit = Hit::Segment(section, at as u8);
            if self.visible(rect.y0, rect.y1) {
                let (_, state) = kit.segment(self.b, app_details::details::battle::key(hit), rect, label, label, on, true, self.hovered(rect), false);
                self.states.push(state);
            }
            self.hits.push((rect, hit));
            self.node(app_details::details::battle::key(hit), egui::accesskit::Role::Tab, label, on.then(|| "selected".to_owned()), rect);
            x += w + c.tab_gap;
        }
        if let Some(label) = tail {
            let rect = Rect::new(x, track.y0 + pad, x + tail_w, track.y1 - pad);
            let on = usize::from(chosen) >= kept;
            let open = self.overflow == Some(section);
            let ink = if on { c.tab_selected_ink } else { c.tab_ink };
            let chevron = c.battle_chevron_size;
            let text_w = rect.width() - chevron;
            if self.visible(rect.y0, rect.y1) {
                let (_, state) = kit.segment(self.b, Key::of(("battle seg tail", section as u8)), rect, "", &label, on, true, open || self.hovered(rect), false);
                self.states.push(state);
            }
            self.put(Key::of(("battle seg tail label", section as u8)), &label, c.tab_font, ink, rect.x0 + half(text_w), rect.y0, rect.height(), Align::Middle, Some(text_w));
            let cx = rect.x1 - c.tab_pad_x - half(chevron);
            let chev = Rect::new(cx - half(chevron), rect.y0 + half(rect.height() - chevron), cx + half(chevron), rect.y0 + half(rect.height() + chevron));
            if self.visible(chev.y0, chev.y1) {
                let colour = self.ink(ink);
                widget_core::icons::draw_marks(self.b, Key::of(("battle seg chevron", section as u8)), chev, widget_core::icons::Icon::ChevronDown, colour);
            }
            let hit = Hit::Overflow(section);
            self.hits.push((rect, hit));
            self.node(app_details::details::battle::key(hit), egui::accesskit::Role::ComboBox, &label, Some(if open { "expanded" } else { "collapsed" }.to_owned()), rect);
            if open {
                self.menu = Some(Overflow { section, anchor: rect, items: labels.iter().enumerate().skip(kept).map(|(at, label)| (at as u8, label.clone())).collect(), chosen });
            }
        }
        track.x1
    }

    fn more(&mut self, section: Section, side: u8, hidden: usize) {
        let height = self.c.battle_row_height;
        let open = self.expanded.contains(&(section, side));
        let label = if open { FEWER.to_owned() } else { format!("+{} {MORE}", whole(hidden as i64)) };
        let hit = Hit::More(section, side);
        let shaped = self.shape(&label, TypeRole::Body, None);
        let rect = Rect::new(self.x0, self.y, self.x0 + shaped.width + self.c.tab_pad_x, self.y + height);
        let ink = if self.hovered(rect) { ColourRole::TextPrimary } else { ColourRole::TextTertiary };
        self.put(app_details::details::battle::key(hit), &label, TypeRole::Body, ink, self.x0, self.y, height, Align::Start, None);
        self.hits.push((rect, hit));
        self.node(app_details::details::battle::key(hit), egui::accesskit::Role::Button, &label, Some(if open { "expanded" } else { "collapsed" }.to_owned()), rect);
        self.y += height;
    }

    fn shown_rows(&self, section: Section, side: u8, rows: usize) -> usize {
        if self.expanded.contains(&(section, side)) { usize::MAX } else { rows }
    }

    fn note(&mut self, key: Key, text: &str) {
        let height = self.c.battle_row_height;
        self.put(key, text, TypeRole::Body, ColourRole::TextTertiary, self.x0, self.y, height, Align::Start, Some(self.width()));
        self.y += height;
    }

    fn gap(&mut self) {
        self.y += self.c.battle_dot_size;
    }
}


fn series(tokens: &Tokens, slot: u8) -> Color {
    tokens.series.slot(usize::from(slot)).map_or_else(|| tokens.colour(ColourRole::TextSecondary).into(), Into::into)
}

pub fn lay(b: &mut SceneBuilder, rect: Rect, input: &Input<'_>, tokens: &Tokens, text: &dyn TextMeasure) -> Out {
    let styles = tokens.styles();
    let c = &styles.chrome;
    let held = input.held;
    let clip = b.clip(rect);
    b.set_clip(clip);
    let mut pen = Pen {
        b,
        tokens,
        text,
        art: input.art,
        c,
        stack_opacity: styles.time_chart.stack_fill_opacity,
        stack_edge: styles.time_chart.stack_edge,
        x0: rect.x0 + c.battle_pane_pad_x,
        x1: rect.x1 - c.battle_pane_pad_x,
        y: rect.y0 + c.battle_pane_pad_top - held.scroll,
        view: rect,
        pointer: held.pane_pointer,
        hits: vec![(rect, Hit::Pane)],
        nodes: Vec::new(),
        wants: Vec::new(),
        card: None,
        sides: crate::battle_paint::side_colours(tokens),
        overflow: held.overflow,
        expanded: &held.expanded,
        menu: None,
        kit: crate::parts::Kit { tokens, styles: &styles, text },
        states: Vec::new(),
        clip,
        shares: &held.fold_shares,
        heights: &held.fold_heights,
        folding: None,
        measured: Vec::new(),
        phase: held.pulse_phase(),
    };
    let start = pen.y;
    match held.kind {
        BattleKind::Land => land(&mut pen, input),
        BattleKind::Naval => naval(&mut pen, input),
    }
    pen.end_fold();
    let content_height = pen.y - start + c.battle_pane_pad_top + c.battle_pane_pad_bottom;
    pen.kit.scrollbar(pen.b, rect, held.scroll, content_height);
    if let Some(card) = pen.card.take() {
        draw_card(&mut pen, &card, rect);
    }
    if let Some(menu) = pen.menu.take() {
        draw_overflow(&mut pen, &menu, rect);
    }
    pen.b.set_clip(ClipId::WIDGET);
    Out { content_height, hits: pen.hits, nodes: pen.nodes, controls: pen.states, wants: pen.wants, folds: pen.measured }
}

fn draw_overflow(pen: &mut Pen<'_, '_>, menu: &Overflow, view: Rect) {
    let c = pen.c;
    let pad = c.widget_menu_pad;
    let row = c.widget_menu_row_height;
    let widest = menu.items.iter().map(|(_, label)| pen.shape(label, chrome_controls::scene::row_font(true), None).width).fold(0.0_f32, f32::max);
    let width = (widest + twice(pad + c.widget_menu_row_pad_x) + c.widget_menu_icon_size + c.widget_menu_row_gap).min(view.width());
    let height = twice(pad) + row * menu.items.len() as f32;
    let x0 = menu.anchor.x0.min(view.x1 - width).max(view.x0);
    let below = menu.anchor.y1 + c.tab_track_pad;
    let y0 = if below + height <= view.y1 { below } else { (menu.anchor.y0 - c.tab_track_pad - height).max(view.y0) };
    let rect = Rect::new(x0, y0, x0 + width, y0 + height);
    crate::plate::plate(pen.b, Key::of(("battle overflow menu", menu.section as u8)), rect, pen.tokens, pen.tokens.radius.get(c.overlay_radius), scene_style::FloatingSurface::Menu, true);
    pen.hits.push((rect, Hit::Pane));
    let kit = pen.kit;
    let mut y = y0 + pad;
    for (at, label) in &menu.items {
        let r = Rect::new(x0 + pad, y, x0 + width - pad, y + row);
        let on = *at == menu.chosen;
        let hit = Hit::Segment(menu.section, *at);
        let (_, state) = kit.row(pen.b, Key::of(("battle overflow row", menu.section as u8, *at)), r, label, on, pen.hovered(r), false);
        pen.states.push(state);
        pen.hits.push((r, hit));
        pen.node(app_details::details::battle::key(hit), egui::accesskit::Role::MenuItemRadio, label, on.then(|| "selected".to_owned()), r);
        y += row;
    }
}

struct Names {
    lead: Sides<Option<Country>>,
    more: Sides<usize>,
    all: Sides<Vec<String>>,
    flags: Sides<Vec<Option<Arc<str>>>>,
}

impl Names {
    fn uncounted(&self, side: usize, c: &ChromeStyle) -> Option<String> {
        let shown = self.flags[side].iter().take(c.battle_flags_count as usize).filter(|flag| flag.is_some()).count();
        (shown <= self.more[side] && self.more[side] > 0).then(|| widget_data::tooltip::more(self.more[side]))
    }
}

fn names(slots: Sides<&[u32]>, countries: &dyn Fn(u32) -> Option<Country>) -> Names {
    let resolved: Sides<Vec<Country>> = slots.map(|slots| slots.iter().map(|&slot| countries(slot).unwrap_or(Country { name: String::new(), art: None })).collect());
    Names {
        lead: [resolved[0].first().cloned(), resolved[1].first().cloned()],
        more: [resolved[0].len().saturating_sub(1), resolved[1].len().saturating_sub(1)],
        all: [resolved[0].iter().map(|c| c.name.clone()).collect(), resolved[1].iter().map(|c| c.name.clone()).collect()],
        flags: [resolved[0].iter().map(|c| c.art.clone()).collect(), resolved[1].iter().map(|c| c.art.clone()).collect()],
    }
}

fn names_block(pen: &mut Pen<'_, '_>, names: &Names, won: Option<usize>) {
    let c = pen.c;
    let line = c.battle_row_height;
    let top = pen.y;
    let needs = [0, 1].map(|side| {
        let flags = names.flags[side].len().min(c.battle_flags_count as usize) as f32;
        let more = names.uncounted(side, c).map_or(0.0, |more| pen.shape(&more, TypeRole::Data, None).width + half(c.battle_dot_size));
        let name = names.lead[side].as_ref().map_or(0.0, |country| pen.shape(&country.name, TypeRole::BodyStrong, None).width);
        flags * (c.battle_flag_width + half(c.battle_dot_size)) + half(c.battle_dot_size) + name.ceil() + more
    });
    let both = (pen.width() - twice(c.battle_dot_size)).max(0.0);
    let shares = [0, 1].map(|side| if needs[1 - side] < half(both) { both - needs[1 - side] } else { half(both) });
    for side in 0..2 {
        let right = side == 1;
        let dir = if right { -1.0 } else { 1.0 };
        let mut x = if right { pen.x1 } else { pen.x0 };
        let flags = names.flags[side].iter().take(pen.c.battle_flags_count as usize).cloned().collect::<Vec<_>>();
        for (at, flag) in flags.iter().enumerate() {
            let w = c.battle_flag_width;
            let fx = if right { x - w } else { x };
            if let Some(handle) = flag {
                let icon = Icon { handle: Arc::clone(handle), width: w, height: c.battle_flag_height, tinted: false };
                pen.icon(Key::of(("battle flag", side as u8, at as u8)), &icon, fx, top, line);
            }
            x += dir * (w + half(c.battle_dot_size));
        }
        if !flags.is_empty() {
            x += dir * half(c.battle_dot_size);
        }
        let name = names.lead[side].as_ref().map_or(BLANK_VALUE, |country| country.name.as_str());
        let more = names.uncounted(side, c);
        let count_w = more.as_ref().map_or(0.0, |n| pen.shape(n, TypeRole::Data, None).width + half(c.battle_dot_size));
        let used = if right { pen.x1 - x } else { x - pen.x0 };
        let room = (shares[side] - used - count_w).max(0.0);
        let w = pen.put(Key::of(("battle side name", side as u8)), name, TypeRole::BodyStrong, ColourRole::TextPrimary, x, top, line, if right { Align::End } else { Align::Start }, Some(room));
        x += dir * (w + half(c.battle_dot_size));
        if let Some(more) = more {
            pen.put(Key::of(("battle side more", side as u8)), &more, TypeRole::Data, ColourRole::TextTertiary, x, top, line, if right { Align::End } else { Align::Start }, None);
        }
        let role_top = top + line;
        let mut x = if right { pen.x1 } else { pen.x0 };
        let mark = c.battle_mark_size;
        let mark_rect = if right { Rect::new(x - mark, role_top + half(line - mark), x, role_top + half(line + mark)) } else { Rect::new(x, role_top + half(line - mark), x + mark, role_top + half(line + mark)) };
        if pen.visible(mark_rect.y0, mark_rect.y1) {
            let colour = pen.sides[side];
            let radius = pen.c.battle_mark_radius;
            pen.b.rect(Key::of(("battle side mark", side as u8)), mark_rect, &RectStyle::fill(colour).radius(radius));
        }
        x += dir * (mark + half(c.battle_dot_size));
        let role = if right { DEFENDER } else { ATTACKER };
        let w = pen.put(Key::of(("battle side role", side as u8)), role, TypeRole::Body, ColourRole::TextSecondary, x, role_top, line, if right { Align::End } else { Align::Start }, None);
        x += dir * (w + c.battle_dot_size);
        if won == Some(side) {
            pen.put(Key::of(("battle side won", side as u8)), WON, TypeRole::DataStrong, ColourRole::TextPrimary, x, role_top, line, if right { Align::End } else { Align::Start }, None);
        }
        let bounds = Rect::new(if right { half(pen.x0 + pen.x1) } else { pen.x0 }, top, if right { pen.x1 } else { half(pen.x0 + pen.x1) }, top + twice(line));
        let mut value = names.all[side].join(", ");
        if won == Some(side) {
            value = format!("{value}; {WON}");
        }
        pen.node(Key::of(("battle side access", side as u8)), egui::accesskit::Role::Group, role, Some(value), bounds);
        if pen.hovered(bounds) && (names.more[side] > 0 || pen.shape(name, TypeRole::BodyStrong, None).width > room) {
            let lines = names.all[side].iter().zip(&names.flags[side]).map(|(name, flag)| Line::Country(name.clone(), flag.clone())).collect();
            pen.card = Some(Card { anchor: bounds, icon: None, title: role.to_owned(), subtitle: None, lines });
        }
    }
    pen.y += twice(line) + half(c.battle_dot_size);
}

fn hero(pen: &mut Pen<'_, '_>, label: &str, values: Sides<Option<i64>>, shown: Sides<String>) {
    let c = pen.c;
    let height = c.battle_hero_height;
    let top = pen.y;
    let room = pen.width() * c.battle_hero_room_ratio;
    let wa = pen.put(Key::of("battle hero a"), &shown[0], c.battle_hero_font, ColourRole::TextPrimary, pen.x0, top, height, Align::Start, Some(room));
    let wb = pen.put(Key::of("battle hero b"), &shown[1], c.battle_hero_font, ColourRole::TextPrimary, pen.x1, top, height, Align::End, Some(room));
    let mid = Rect::new(pen.x0 + wa + twice(c.battle_dot_size), top, pen.x1 - wb - twice(c.battle_dot_size), top + height);
    let label_h = if matches!(values, [Some(a), Some(b)] if a + b > 0) { half(height) } else { height };
    pen.put(Key::of("battle hero label"), label, TypeRole::Body, ColourRole::TextSecondary, half(mid.x0 + mid.x1), top, label_h, Align::Middle, Some(mid.width()));
    if let [Some(a), Some(b)] = values
        && a + b > 0
    {
        let share = a as f64 / (a + b) as f64;
        let split_top = top + label_h;
        let sw = c.battle_split_label_width;
        let [pa, pb] = split_percents(share);
        pen.put(Key::of("battle hero pa"), &pa, TypeRole::LabelStrong, ColourRole::TextSecondary, mid.x0, split_top, label_h, Align::Start, Some(sw));
        pen.put(Key::of("battle hero pb"), &pb, TypeRole::LabelStrong, ColourRole::TextSecondary, mid.x1, split_top, label_h, Align::End, Some(sw));
        let bar = Rect::new(mid.x0 + sw, split_top + half(label_h - c.battle_split_height), (mid.x1 - sw).max(mid.x0 + sw), split_top + half(label_h + c.battle_split_height));
        if pen.visible(bar.y0, bar.y1) {
            let cut = bar.x0 + bar.width() * share as f32;
            let radius = c.battle_split_radius;
            let (ca, cb) = (pen.sides[0], pen.sides[1]);
            if cut > bar.x0 {
                pen.b.rect(Key::of("battle hero split a"), Rect::new(bar.x0, bar.y0, cut, bar.y1), &RectStyle::fill(ca).radius(radius).corners(scene_marks::Corners::ROUND_LEFT));
            }
            if cut < bar.x1 {
                pen.b.rect(Key::of("battle hero split b"), Rect::new(cut, bar.y0, bar.x1, bar.y1), &RectStyle::fill(cb).radius(radius).corners(scene_marks::Corners::ROUND_RIGHT));
            }
        }
    }
    pen.node(Key::of("battle hero"), egui::accesskit::Role::Row, label, Some(format!("{ATTACKER} {}, {DEFENDER} {}", shown[0], shown[1])), Rect::new(pen.x0, top, pen.x1, top + height));
    pen.y += height + half(c.battle_dot_size);
}

fn known<T: Copy>(figure: &Figure<T>) -> Option<T> {
    match figure {
        Figure::Known { value, .. } => Some(*value),
        Figure::Missing(_) => None,
    }
}

fn shown<T: Copy>(figure: Option<T>, fmt: impl Fn(T) -> String) -> String {
    figure.map_or_else(|| BLANK_VALUE.to_owned(), fmt)
}

fn waiting(pen: &mut Pen<'_, '_>, why: Option<&str>, retry: bool) {
    let Some(why) = why else {
        let area = Rect::new(pen.x0, pen.y, pen.x1, pen.y + pen.c.battle_fold_height);
        let (kit, phase) = (pen.kit, pen.phase);
        kit.busy(pen.b, Key::of(("battle pane busy", area.y0.to_bits())), area, phase);
        pen.y = area.y1;
        return;
    };
    pen.note(Key::of("battle pane note"), why);
    if retry {
        let h = pen.c.battle_retry_height;
        let w = pen.c.battle_retry_width;
        let r = Rect::new(pen.x0, pen.y, pen.x0 + w, pen.y + h);
        let band = pen.ink(pen.c.button_band);
        let radius = pen.tokens.radius.get(pen.c.control_radius);
        pen.b.rect(Key::of("battle retry band"), r, &RectStyle::fill(band).radius(radius));
        pen.put(Key::of("battle retry label"), TRY_AGAIN, pen.c.button_font, pen.c.button_ink, r.x0 + half(w), r.y0, h, Align::Middle, None);
        pen.hits.push((r, Hit::Retry));
        pen.node(app_details::details::battle::key(Hit::Retry), egui::accesskit::Role::Button, TRY_AGAIN, None, r);
        pen.y += h;
    }
}

fn land(pen: &mut Pen<'_, '_>, input: &Input<'_>) {
    let held = input.held;
    let course = match &held.land_course {
        CourseState::Ready(course) => course,
        CourseState::Wanted | CourseState::Loading => return waiting(pen, None, false),
        CourseState::Missing(_) => return waiting(pen, Some(app_details::missing::BLANK_VALUE), false),
        CourseState::Failed(why) => return waiting(pen, Some(&format!("{COURSE_UNREAD} {why}")), true),
    };
    let hour = input.hour;
    let span = held.clock.as_ref().map(app_details::details::battle::Local::span);
    let settled = course.settled(hour, span, input.as_of);
    let won = match course.result_at(hour, settled) {
        ResultAt::AttackerWon => Some(0),
        ResultAt::DefenderWon => Some(1),
        _ => None,
    };
    let who = course.countries_at(hour, settled);
    let names = names([&who[0].slots, &who[1].slots], input.countries);
    names_block(pen, &names, won);
    let figures = course.figures_at(hour, settled, input.as_of, hour_of);
    let casualties = [known(&figures[0].casualties), known(&figures[1].casualties)];
    hero(pen, CASUALTIES, casualties, casualties.map(|value| shown(value, whole)));
    let rows = held.rows.rows();
    let elapsed = days_since(hour, course.start_hour);
    let per_day = casualties.map(|value| value.map(|value| (value as f64 / elapsed.max(1.0)).round() as i64));
    pen.rule(Key::of("battle numbers rule 1"), pen.y);
    pen.y += pen.c.battle_control_gap();
    pen.row(Key::of("battle row per day"), PER_DAY, per_day.map(|value| shown(value, whole)));
    pen.row(Key::of("battle row ic"), IC_LOST, [0, 1].map(|side| shown(known(&figures[side].ic_fixed5), fixed5)));
    pen.rule(Key::of("battle numbers rule 2"), pen.y);
    pen.y += pen.c.battle_control_gap();
    pen.row(Key::of("battle row men"), MEN, [0, 1].map(|side| shown(known(&figures[side].men), whole)));
    let joined = [0, 1].map(|side| rows.and_then(|rows| rows.land.joined(hour, side)).map(|n| n as i64));
    pen.row(Key::of("battle row joined"), DIVISIONS_JOINED, joined.map(|value| shown(value, whole)));
    pen.gap();

    let labels: Vec<String> = [CASUALTIES, PER_DAY, MEN, DIVISIONS, PROGRESS].iter().map(|s| (*s).to_owned()).collect();
    let chosen = held.chosen(Section::Course).min(COURSE_PROGRESS);
    if pen.fold(Section::Course, CASUALTIES, None, Some((&labels, chosen)), held.is_open(Section::Course)) {
        course_chart(pen, course, rows, chosen, hour);
    }
    equipment(pen, course, held, rows, hour, settled, input.as_of);
    forces(pen, held, rows, hour, course.start_hour);
    reinforcements(pen, held, rows, hour, course.start_hour);
    tactics(pen, held, rows, hour);
    weather(pen, held, rows, hour);
}

struct Plot {
    start: i32,
    end: i32,
    max: f64,
    min: f64,
    percent: bool,
    only: Option<f64>,
}

fn only(all: &[Series]) -> Option<f64> {
    let mut values = all.iter().flat_map(|s| s.points.iter().filter_map(|p| p.1));
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

#[derive(Clone)]
struct Series {
    colour: Color,
    points: Vec<(i32, Option<f64>)>,
}



fn chart_frame(pen: &mut Pen<'_, '_>, key: u8, plot: &Plot) -> Rect {
    let c = pen.c;
    let labels = value_labels(plot.min, plot.max, plot.percent, plot.only);
    let widest = labels.iter().map(|(_, label)| pen.shape(label, TypeRole::Label, None).width.ceil()).fold(0.0_f32, f32::max);
    let axis = c.battle_axis_width.max(widest + c.battle_dot_size);
    let foot = c.battle_row_height;
    let top = pen.y + c.battle_dot_size;
    let area = Rect::new(pen.x0 + axis, top, pen.x1, top + c.battle_plot_height);
    for (at, (frac, label)) in labels.into_iter().enumerate() {
        let y = area.y1 - area.height() * frac;
        pen.put(Key::of(("battle chart y", key, at as u8)), &label, TypeRole::Label, ColourRole::TextTertiary, area.x0 - c.battle_dot_size, y - half(foot), foot, Align::End, None);
        if pen.visible(y, y + c.control_stroke) {
            let colour = pen.ink(ColourRole::Hairline);
            pen.b.rect(Key::of(("battle chart grid", key, at as u8)), Rect::new(area.x0, y, area.x1, y + c.control_stroke), &RectStyle::fill(colour));
        }
    }
    for (at, label) in day_labels(plot.start, plot.end) {
        let align = [Align::Start, Align::Middle, Align::End][at];
        let x = area.x0 + align.of(area.width());
        pen.put(Key::of(("battle chart x", key, at as u8)), &label, TypeRole::Label, ColourRole::TextTertiary, x, area.y1, foot, align, None);
    }
    pen.y = area.y1 + foot + c.battle_dot_size;
    area
}

fn x_of(area: Rect, plot: &Plot, hour: f64) -> f32 {
    let span = f64::from((plot.end - plot.start).max(1));
    area.x0 + (((hour - f64::from(plot.start)) / span).clamp(0.0, 1.0) as f32) * area.width()
}

fn y_of(area: Rect, plot: &Plot, value: f64) -> f32 {
    let span = (plot.max - plot.min).max(f64::EPSILON);
    area.y1 - (((value - plot.min) / span).clamp(0.0, 1.0) as f32) * area.height()
}

fn draw_lines(pen: &mut Pen<'_, '_>, key: u8, area: Rect, plot: &Plot, all: &[Series]) {
    if !pen.visible(area.y0, area.y1) {
        return;
    }
    let width = pen.c.battle_chart_line_width;
    for (s, series) in all.iter().enumerate() {
        let mut last: Option<Point> = None;
        for (at, (hour, value)) in series.points.iter().enumerate() {
            let Some(value) = value else {
                last = None;
                continue;
            };
            let point = Point::new(x_of(area, plot, f64::from(*hour)), y_of(area, plot, *value));
            if let Some(prev) = last {
                pen.b.line(Key::of(("battle chart line", key, s as u8, at as u32)), (prev, point), width, series.colour);
            }
            last = Some(point);
        }
    }
}

fn playhead(pen: &mut Pen<'_, '_>, key: u8, area: Rect, plot: &Plot, hour: i32) {
    let x = x_of(area, plot, f64::from(hour));
    if pen.visible(area.y0, area.y1) {
        let colour = pen.ink(ColourRole::TextSecondary);
        pen.b.line(Key::of(("battle chart head", key)), (Point::new(x, area.y0), Point::new(x, area.y1)), pen.c.control_stroke, colour);
    }
}

fn hover_hour(pen: &Pen<'_, '_>, area: Rect, plot: &Plot, upto: i32) -> Option<i32> {
    let [x, y] = pen.pointer?;
    if x < area.x0 || x > area.x1 || y < area.y0 || y > area.y1 || y < pen.view.y0 || y > pen.view.y1 {
        return None;
    }
    let frac = f64::from((x - area.x0) / area.width().max(1.0));
    let hour = (f64::from(plot.start) + frac * f64::from(plot.end - plot.start)).round() as i32;
    (hour <= upto).then_some(hour)
}

fn hover_line(pen: &mut Pen<'_, '_>, key: u8, area: Rect, plot: &Plot, hour: i32) {
    let x = x_of(area, plot, f64::from(hour));
    let colour = pen.ink(ColourRole::TextTertiary);
    pen.b.dashed(Key::of(("battle chart hover", key)), (Point::new(x, area.y0), Point::new(x, area.y1)), pen.c.control_stroke, colour, (pen.c.dash_gap, pen.c.dash_gap), 0.0);
}

fn hover_dots(pen: &mut Pen<'_, '_>, key: u8, area: Rect, plot: &Plot, all: &[Series], hour: i32) {
    if !pen.visible(area.y0, area.y1) {
        return;
    }
    let radius = half(pen.c.battle_mark_size);
    let edge = pen.ink(ColourRole::GlassPanelFlat);
    for (at, series) in all.iter().enumerate() {
        if let Some(value) = at_hour(&series.points, hour) {
            let (x, y) = (x_of(area, plot, f64::from(hour)), y_of(area, plot, value));
            pen.b.rect(Key::of(("battle chart dot", key, at as u8)), Rect::new(x - radius, y - radius, x + radius, y + radius), &RectStyle::fill(series.colour).radius(radius).stroke(pen.c.control_stroke, edge));
        }
    }
}

fn at_hour(points: &[(i32, Option<f64>)], hour: i32) -> Option<f64> {
    points.iter().take_while(|(at, _)| *at <= hour).last().and_then(|(_, value)| *value)
}

fn course_chart(pen: &mut Pen<'_, '_>, course: &LandBattleCourse, rows: Option<&BattleRows>, chosen: u8, hour: i32) {
    let end = course.end_hour.unwrap_or(hour).max(hour).max(course.start_hour + 1);
    let upto = hour;
    let (all, percent): (Vec<Series>, bool) = match chosen {
        COURSE_CASUALTIES => (course.casualty_series(upto).iter().enumerate().map(|(side, runs)| Series { colour: pen.sides[side], points: steps(runs) }).collect(), false),
        COURSE_PER_DAY => {
            ((0..PAIR).map(|side| Series { colour: pen.sides[side], points: daily_losses(course, side, upto) }).collect(), false)
        }
        COURSE_MEN => {
            let men = |side: usize| -> Vec<(i32, Option<f64>)> {
                course.runs.iter().filter(|run| run.first_hour <= upto).flat_map(|run| {
                    let value = run.men[side].as_ref().ok().map(|&men| men as f64);
                    [(run.first_hour, value), (run.last_hour.min(upto), value)]
                }).collect()
            };
            ((0..2).map(|side| Series { colour: pen.sides[side], points: men(side) }).collect(), false)
        }
        COURSE_DIVISIONS => (course.division_series(upto).iter().enumerate().map(|(side, runs)| Series { colour: pen.sides[side], points: steps(runs) }).collect(), false),
        _ => {
            let points: Vec<(i32, Option<f64>)> = rows.map(|rows| rows.land.upto(upto).iter().map(|held| (held.hour, held.progress.as_ref().ok().map(|&p| per_mille(p as i64)))).collect()).unwrap_or_default();
            (vec![Series { colour: pen.sides[0], points }], true)
        }
    };
    let max = if percent { PERCENT } else { nice(all.iter().flat_map(|s| s.points.iter().filter_map(|p| p.1)).fold(0.0, f64::max)) };
    let plot = Plot { start: course.start_hour, end, max, min: 0.0, percent, only: only(&all) };
    let area = chart_frame(pen, Section::Course as u8, &plot);
    if percent {
        progress_bands(pen, area, &plot, &all[0].points);
    }
    draw_lines(pen, Section::Course as u8, area, &plot, &all);
    if percent {
        let mid = y_of(area, &plot, half(PERCENT as f32).into());
        let colour = pen.ink(ColourRole::TextTertiary);
        pen.b.dashed(Key::of("battle progress half"), (Point::new(area.x0, mid), Point::new(area.x1, mid)), pen.c.control_stroke, colour, (pen.c.dash_length, pen.c.dash_gap), 0.0);
        withheld(pen, area, &plot, rows, upto);
    }
    playhead(pen, Section::Course as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, upto) {
        hover_line(pen, Section::Course as u8, area, &plot, at);
        hover_dots(pen, Section::Course as u8, area, &plot, &all, at);
        let labels = [CASUALTIES, PER_DAY, MEN, DIVISIONS, PROGRESS];
        let fmt = |value: Option<f64>| value.map_or_else(|| BLANK_VALUE.to_owned(), |v| if percent { widget_data::format::percent_text(v.round() as i64) } else { whole(v.round() as i64) });
        let mut lines = Vec::new();
        if percent {
            lines.push(Line::Side(0, ATTACKER.to_owned(), fmt(at_hour(&all[0].points, at))));
            if let Some(forces) = rows.and_then(|rows| rows.land.last_at(at)).and_then(|held| held.sides.as_ref().ok()) {
                for (side, role) in [ATTACKER, DEFENDER].iter().enumerate() {
                    let value = forces[side].organisation.as_ref().map_or_else(|_| BLANK_VALUE.to_owned(), |&org| fixed5(org));
                    lines.push(Line::Side(side, format!("{role} {ORGANISATION}"), value));
                }
            }
        } else {
            for (side, role) in [ATTACKER, DEFENDER].iter().enumerate() {
                lines.push(Line::Side(side, (*role).to_owned(), fmt(at_hour(&all[side].points, at))));
            }
        }
        pen.card = Some(Card { anchor: Rect::new(x_of(area, &plot, f64::from(at)), area.y0, x_of(area, &plot, f64::from(at)) + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen.min(COURSE_PROGRESS))], hour_of(at)), subtitle: None, lines });
    }
}

fn progress_bands(pen: &mut Pen<'_, '_>, area: Rect, plot: &Plot, points: &[(i32, Option<f64>)]) {
    if !pen.visible(area.y0, area.y1) {
        return;
    }
    let (ca, cb) = (pen.sides[0].with_alpha(pen.c.battle_progress_fill_opacity), pen.sides[1].with_alpha(pen.c.battle_progress_fill_opacity));
    for (at, window) in points.windows(PAIR).enumerate() {
        let ((h0, v0), (h1, _)) = (window[0], window[1]);
        let Some(v0) = v0 else { continue };
        let (x0, x1) = (x_of(area, plot, f64::from(h0)), x_of(area, plot, f64::from(h1)));
        let y = y_of(area, plot, v0);
        pen.b.rect(Key::of(("battle progress a", at as u32)), Rect::new(x0, y, x1.max(x0), area.y1), &RectStyle::fill(ca));
        pen.b.rect(Key::of(("battle progress b", at as u32)), Rect::new(x0, area.y0, x1.max(x0), y), &RectStyle::fill(cb));
    }
}

fn withheld(pen: &mut Pen<'_, '_>, area: Rect, plot: &Plot, rows: Option<&BattleRows>, upto: i32) {
    let Some(rows) = rows else { return };
    let hatch = Hatch { pitch: pen.c.battle_chart_hatch_pitch, width: pen.c.control_stroke, radius: 0.0, line: pen.ink(ColourRole::TextTertiary).with_alpha(pen.c.disabled_opacity), ground: Color::TRANSPARENT };
    let mut gap: Option<(i32, i32, String)> = None;
    let mut spans = Vec::new();
    for held in rows.land.upto(upto) {
        match (&held.progress, &mut gap) {
            (Err(why), Some((_, last, _))) => {
                *last = held.hour;
                let _ = why;
            }
            (Err(why), None) => gap = Some((held.hour, held.hour, why.clone())),
            (Ok(_), _) => spans.extend(gap.take()),
        }
    }
    spans.extend(gap);
    for (at, (first, last, why)) in spans.into_iter().enumerate() {
        let r = Rect::new(x_of(area, plot, f64::from(first)), area.y0, x_of(area, plot, f64::from(last + 1)).max(x_of(area, plot, f64::from(first)) + pen.c.control_stroke), area.y1);
        pen.b.hatch(Key::of(("battle progress withheld", at as u32)), r, &hatch);
        if pen.hovered(r) {
            pen.card = Some(Card { anchor: r, icon: None, title: PROGRESS.to_owned(), subtitle: None, lines: vec![Line::Pair(why, String::new())] });
        }
    }
}

fn equipment(pen: &mut Pen<'_, '_>, course: &LandBattleCourse, held: &Held, rows: Option<&BattleRows>, hour: i32, settled: bool, as_of: i32) {
    let eq = course.equipment_at(hour, settled, as_of, &|variant| rows.and_then(|rows| rows.design_names.get(&variant)).cloned());
    let designs = eq.as_ref().map(|eq| eq.sides.iter().filter_map(|side| side.as_ref().ok()).map(Vec::len).sum::<usize>());
    if !pen.fold(Section::Equipment, EQUIPMENT_LOST, designs.map(|n| whole(n as i64)), None, held.is_open(Section::Equipment)) {
        return;
    }
    let Some(eq) = eq else {
        pen.note(Key::of("battle eq none"), BLANK_VALUE);
        return;
    };
    for side in 0..2 {
        let role = [ATTACKER, DEFENDER][side];
        let line = pen.c.battle_row_height;
        side_heading(pen, Key::of(("battle eq side", side as u8)), side, role);
        let Ok(list) = &eq.sides[side] else {
            pen.note(Key::of(("battle eq missing", side as u8)), BLANK_VALUE);
            continue;
        };
        let mut by_ic: Vec<_> = list.iter().collect();
        by_ic.sort_by(|a, b| b.ic_fixed5.unwrap_or(0).cmp(&a.ic_fixed5.unwrap_or(0)).then(b.amount_raw.cmp(&a.amount_raw)));
        let total_ic: i64 = by_ic.iter().filter_map(|item| item.ic_fixed5).sum();
        let bar = Rect::new(pen.x0, pen.y + half(line - pen.c.battle_bar_height), pen.x1, pen.y + half(line + pen.c.battle_bar_height));
        if total_ic > 0 && pen.visible(bar.y0, bar.y1) {
            let mut x = bar.x0;
            for (at, item) in by_ic.iter().take(EQUIPMENT_ROWS).enumerate() {
                let w = bar.width() * item.ic_fixed5.unwrap_or(0) as f32 / total_ic as f32;
                let colour = pen.sides[side].with_alpha(1.0 - at as f32 * pen.c.battle_equipment_shade_opacity);
                pen.b.rect(Key::of(("battle eq share", side as u8, at as u8)), Rect::new(x, bar.y0, x + w, bar.y1), &RectStyle::fill(colour));
                x += w;
            }
            let rest = pen.ink(ColourRole::FillControl);
            pen.b.rect(Key::of(("battle eq share rest", side as u8)), Rect::new(x, bar.y0, bar.x1, bar.y1), &RectStyle::fill(rest));
        }
        pen.y += line;
        let shown = pen.shown_rows(Section::Equipment, side as u8, EQUIPMENT_ROWS);
        for (at, item) in by_ic.iter().take(shown).enumerate() {
            let top = pen.y;
            let r = Rect::new(pen.x0, top, pen.x1, top + line);
            let units = fixed5(item.amount_raw);
            let ic = item.ic_fixed5.map_or_else(|| BLANK_VALUE.to_owned(), fixed5);
            let k = Key::of(("battle eq row", side as u8, at));
            let w_ic = twice(pen.c.battle_axis_width);
            pen.put(k.child("ic"), &ic, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x1, top, line, Align::End, Some(w_ic));
            pen.put(k.child("units"), &units, TypeRole::Figure, ColourRole::TextSecondary, pen.x1 - w_ic, top, line, Align::End, Some(w_ic));
            pen.put(k.child("name"), &item.name, TypeRole::Body, ColourRole::TextPrimary, pen.x0, top, line, Align::Start, Some((pen.width() - twice(w_ic)).max(0.0)));
            pen.hits.push((r, Hit::Item(Section::Equipment, item_index(side, at))));
            pen.node(k, egui::accesskit::Role::Row, &item.name, Some(format!("{UNITS_LOST} {units}, {IC_LOST} {ic}")), r);
            if pen.hovered(r) {
                let share = item.ic_fixed5.filter(|_| total_ic > 0).map(|ic| ic as f32 / total_ic as f32);
                let mut lines = vec![Line::Pair(UNITS_LOST.to_owned(), units.clone()), Line::Pair(IC_LOST.to_owned(), ic.clone())];
                if let Some(share) = share {
                    lines.push(Line::Bar { label: SHARE_OF_IC.to_owned(), value: share_percent(share), share, colour: pen.sides[side], icon: None });
                }
                pen.card = Some(Card { anchor: r, icon: None, title: item.name.clone(), subtitle: Some((format!("{role} · {EQUIPMENT_LOST}"), pen.sides[side])), lines });
            }
            pen.y += line;
        }
        if by_ic.len() > EQUIPMENT_ROWS {
            pen.more(Section::Equipment, side as u8, by_ic.len() - EQUIPMENT_ROWS);
        }
    }
    pen.gap();
}

fn side_heading(pen: &mut Pen<'_, '_>, key: Key, side: usize, label: &str) {
    let line = pen.c.battle_row_height;
    let mark = pen.c.battle_mark_size;
    let top = pen.y;
    if pen.visible(top, top + line) {
        let colour = pen.sides[side];
        pen.b.rect(key.child("mark"), Rect::new(pen.x0, top + half(line - mark), pen.x0 + mark, top + half(line + mark)), &RectStyle::fill(colour).radius(pen.c.battle_mark_radius));
    }
    pen.put(key, label, TypeRole::Body, ColourRole::TextSecondary, pen.x0 + mark + pen.c.battle_dot_size, top, line, Align::Start, None);
    pen.y += line;
}

fn forces(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, start: i32) {
    let labels = vec![ORGANISATION.to_owned(), STRENGTH.to_owned()];
    let chosen = held.chosen(Section::Forces).min(1);
    if !pen.fold(Section::Forces, ORGANISATION, None, Some((&labels, chosen)), held.is_open(Section::Forces)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), matches!(held.rows, app_details::details::battle::RowsState::Failed(_))) };
    let hours = rows.land.upto(hour);
    let pick = |side: &native_land::battle_forces::SideHour| -> Option<f64> {
        let value = if chosen == 0 { &side.organisation } else { &side.strength };
        value.as_ref().ok().map(|&v| fixed5_value(v))
    };
    let all: Vec<Series> = (0..2).map(|side| Series { colour: pen.sides[side], points: hours.iter().map(|held| (held.hour, held.sides.as_ref().ok().and_then(|sides| pick(&sides[side])))).collect() }).collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let max = nice(all.iter().flat_map(|s| s.points.iter().filter_map(|p| p.1)).fold(0.0, f64::max));
    let plot = Plot { start, end, max, min: 0.0, percent: false, only: only(&all) };
    let area = chart_frame(pen, Section::Forces as u8, &plot);
    draw_lines(pen, Section::Forces as u8, area, &plot, &all);
    playhead(pen, Section::Forces as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Forces as u8, area, &plot, at);
        hover_dots(pen, Section::Forces as u8, area, &plot, &all, at);
        let lines = (0..2).map(|side| Line::Side(side, [ATTACKER, DEFENDER][side].to_owned(), at_hour(&all[side].points, at).map_or_else(|| BLANK_VALUE.to_owned(), |v| whole(v.round() as i64)))).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen)], hour_of(at)), subtitle: None, lines });
    }
    let now = rows.land.last_at(hour).and_then(|held| held.sides.as_ref().ok());
    let value = |side: usize, strength: bool| now.and_then(|sides| if strength { sides[side].strength.as_ref().ok() } else { sides[side].organisation.as_ref().ok() }).map_or_else(|| BLANK_VALUE.to_owned(), |&v| fixed5(v));
    pen.row(Key::of("battle row org now"), ORGANISATION_NOW, [value(0, false), value(1, false)]);
    pen.row(Key::of("battle row str now"), STRENGTH_NOW, [value(0, true), value(1, true)]);
    let low = |side: usize| rows.land.lowest_organisation(hour, side).map_or_else(|| BLANK_VALUE.to_owned(), |low| format!("{} · {}", fixed5(low.value), short_day(low.hour)));
    pen.row(Key::of("battle row org low"), LOWEST_ORGANISATION, [low(0), low(1)]);
    pen.gap();
}


fn rows_note(held: &Held) -> Option<String> {
    match &held.rows {
        app_details::details::battle::RowsState::Failed(why) => Some(format!("{} {why}", app_details::details::battle::ROWS_UNREAD)),
        _ => None,
    }
}

fn reinforcements(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, start: i32) {
    if !pen.fold(Section::Reinforcements, REINFORCEMENTS, None, None, held.is_open(Section::Reinforcements)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), false) };
    let committed = [0, 1].map(|side| rows.land.committed_ever(hour, side).map_or_else(|| BLANK_VALUE.to_owned(), |n| whole(n as i64)));
    pen.row(Key::of("battle row committed"), DIVISIONS_COMMITTED, committed);
    let reserve = [0, 1].map(|side| rows.land.most_in_reserve(hour, side).map_or_else(|| BLANK_VALUE.to_owned(), |(n, _)| whole(n as i64)));
    pen.row(Key::of("battle row reserve"), MOST_IN_RESERVE, reserve);
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let line = pen.c.battle_row_height;
    let label_w = half(pen.c.battle_row_label_width);
    for side in 0..2 {
        let top = pen.y;
        pen.put(Key::of(("battle arrival label", side as u8)), [ATTACKER, DEFENDER][side], TypeRole::Label, ColourRole::TextSecondary, pen.x0, top, line, Align::Start, Some(label_w));
        let track = Rect::new(pen.x0 + label_w, top + line * pen.c.battle_arrival_top_ratio, pen.x1, top + line * pen.c.battle_arrival_bottom_ratio);
        if pen.visible(track.y0, track.y1) {
            let hair = pen.ink(ColourRole::Hairline);
            pen.b.rect(Key::of(("battle arrival base", side as u8)), Rect::new(track.x0, track.y1 - pen.c.control_stroke, track.x1, track.y1), &RectStyle::fill(hair));
            let colour = pen.sides[side];
            let arrivals = rows.land.arrivals(hour, side);
            let most = arrivals.iter().map(|arrival| arrival.divisions).max().unwrap_or(1).max(1);
            for (at, arrival) in arrivals.iter().enumerate() {
                let span = f64::from((end - start).max(1));
                let x = track.x0 + (f64::from(arrival.hour - start) / span).clamp(0.0, 1.0) as f32 * track.width();
                let h = track.height() * (pen.c.battle_arrival_min_ratio + (1.0 - pen.c.battle_arrival_min_ratio) * arrival.divisions as f32 / most as f32);
                let w = pen.c.battle_arrival_width;
                pen.b.rect(Key::of(("battle arrival", side as u8, at as u32)), Rect::new(x - half(w), track.y1 - h, x + half(w), track.y1), &RectStyle::fill(colour).radius(half(w)));
            }
        }
        let count = rows.land.arrivals(hour, side).iter().map(|arrival| arrival.divisions).sum::<u32>();
        pen.node(Key::of(("battle arrivals", side as u8)), egui::accesskit::Role::Group, ARRIVALS, Some(format!("{} {}", [ATTACKER, DEFENDER][side], whole(i64::from(count)))), Rect::new(pen.x0, top, pen.x1, top + line));
        pen.y += line;
    }
    pen.gap();
}

fn tactics(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32) {
    if !pen.fold(Section::Tactics, TACTICS, None, None, held.is_open(Section::Tactics)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), false) };
    let line = pen.c.battle_row_height;
    for side in 0..2 {
        side_heading(pen, Key::of(("battle tactic side", side as u8)), side, [ATTACKER, DEFENDER][side]);
        let shares = rows.land.tactic_shares(hour, side);
        let total: u32 = shares.iter().map(|share| share.hours).sum();
        if shares.is_empty() {
            pen.note(Key::of(("battle tactic none", side as u8)), BLANK_VALUE);
        }
        let shown = pen.shown_rows(Section::Tactics, side as u8, TACTIC_ROWS);
        for (at, share) in shares.iter().take(shown).enumerate() {
            let top = pen.y;
            let part = share.hours as f32 / total.max(1) as f32;
            let k = Key::of(("battle tactic", side as u8, at));
            let pct = share_percent(part);
            let bar_w = pen.c.battle_tactic_bar_width;
            pen.put(k.child("pct"), &pct, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x1, top, line, Align::End, None);
            let bar = Rect::new(pen.x1 - pen.c.battle_axis_width - bar_w, top + half(line - pen.c.battle_bar_height), pen.x1 - pen.c.battle_axis_width, top + half(line + pen.c.battle_bar_height));
            pen.bar(k.child("bar"), bar, part, pen.sides[side], false);
            let name = rows.tactic_name(&share.tactic).to_owned();
            pen.put(k.child("name"), &name, TypeRole::Body, ColourRole::TextPrimary, pen.x0, top, line, Align::Start, Some((bar.x0 - pen.x0 - pen.c.battle_dot_size).max(0.0)));
            pen.node(k, egui::accesskit::Role::Row, &name, Some(pct), Rect::new(pen.x0, top, pen.x1, top + line));
            pen.y += line;
        }
        if shares.len() > TACTIC_ROWS {
            pen.more(Section::Tactics, side as u8, shares.len() - TACTIC_ROWS);
        }
    }
    pen.gap();
}

fn item_index(side: usize, at: usize) -> u16 {
    u16::try_from(side * ITEMS_PER_SIDE + at.min(ITEMS_PER_SIDE - 1)).unwrap_or(u16::MAX)
}

fn swatch(tokens: &Tokens, swatch: Swatch) -> RectStyle {
    match swatch {
        Swatch::Plain => RectStyle::fill(tokens.colour(ColourRole::FillControl).into()),
        Swatch::Series(slot) => RectStyle::fill(series(tokens, slot)),
        Swatch::Ramp(ramp, per_mille) => {
            let id = match ramp {
                widget_models::heat::Ramp::Diverging => RampId(1),
                widget_models::heat::Ramp::Sequential | widget_models::heat::Ramp::Status => RampId(0),
            };
            RectStyle::paint(scene_marks::Paint::Ramp { ramp: id, t: per_mille_share(per_mille).into(), alpha: 1.0 })
        }
    }
}

fn weather(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32) {
    let days = rows.map(|rows| rows.weather.days(hour)).unwrap_or_default();
    let count = (!days.is_empty()).then(|| format!("{} {}", whole(days.len() as i64), if days.len() == 1 { DAY } else { DAYS }));
    if !pen.fold(Section::Weather, WEATHER, count, None, held.is_open(Section::Weather)) {
        return;
    }
    if rows.is_none() {
        return waiting(pen, rows_note(held).as_deref(), false);
    }
    let codes = native_world::weather::CODES;
    let gap = pen.c.battle_tile_gap;
    let tile_h = pen.c.battle_tile_height;
    let per_row = days.len().clamp(1, pen.c.battle_weather_days_count as usize);
    let tile_w = ((pen.width() - gap * (per_row as f32 - 1.0)) / per_row as f32).max(gap);
    let top = pen.y + gap;
    let mut counts = vec![0_usize; codes.len()];
    let mut missing = 0;
    for (at, day) in days.iter().enumerate() {
        let (row, col) = (at / per_row, at % per_row);
        let r = Rect::new(pen.x0 + col as f32 * (tile_w + gap), top + row as f32 * (tile_h + gap), pen.x0 + col as f32 * (tile_w + gap) + tile_w, top + row as f32 * (tile_h + gap) + tile_h);
        let style = match &day.condition {
            Ok(code) => match codes.iter().position(|known| known.value == *code) {
                Some(found) => {
                    counts[found] += 1;
                    swatch(pen.tokens, codes[found].swatch)
                }
                None => RectStyle::fill(pen.ink(ColourRole::FillControl)),
            },
            Err(_) => {
                missing += 1;
                RectStyle::fill(Color::TRANSPARENT).stroke(pen.c.control_stroke, pen.ink(ColourRole::Hairline))
            }
        };
        if pen.visible(r.y0, r.y1) {
            pen.b.rect(Key::of(("battle weather day", at as u32)), r, &style.radius(gap));
        }
        if pen.hovered(r) {
            let label = match &day.condition {
                Ok(code) => codes.iter().find(|known| known.value == *code).map_or(BLANK_VALUE, |known| known.label).to_owned(),
                Err(why) => {
                    app_details::missing::met("Battle Weather", why, None);
                    BLANK_VALUE.to_owned()
                }
            };
            pen.card = Some(Card { anchor: r, icon: None, title: day_label(day.day), subtitle: None, lines: vec![Line::Pair(label, String::new())] });
        }
    }
    let rows_n = days.len().div_ceil(per_row).max(1);
    pen.y = top + rows_n as f32 * (tile_h + gap) + gap;
    let line = pen.c.battle_row_height;
    let mut x = pen.x0;
    for (at, code) in codes.iter().enumerate().filter(|(at, _)| counts[*at] > 0) {
        let label = format!("{} {}", code.label, counts[at]);
        let w = pen.shape(&label, TypeRole::Body, None).width + pen.c.battle_mark_size + pen.c.battle_legend_gap;
        if x + w > pen.x1 {
            x = pen.x0;
            pen.y += line;
        }
        let mark = pen.c.battle_mark_size;
        let top = pen.y;
        if pen.visible(top, top + line) {
            let style = swatch(pen.tokens, code.swatch).radius(pen.c.battle_mark_radius);
            pen.b.rect(Key::of(("battle weather key", at as u8)), Rect::new(x, top + half(line - mark), x + mark, top + half(line + mark)), &style);
        }
        pen.put(Key::of(("battle weather label", at as u8)), &label, TypeRole::Body, ColourRole::TextSecondary, x + mark + pen.c.battle_dot_size, top, line, Align::Start, None);
        x += w;
    }
    let _ = (missing, x);
    pen.y += line;
    pen.node(Key::of("battle weather"), egui::accesskit::Role::Group, WEATHER, Some(codes.iter().enumerate().filter(|(at, _)| counts[*at] > 0).map(|(at, code)| format!("{} {}", code.label, counts[at])).collect::<Vec<_>>().join(", ")), Rect::new(pen.x0, top, pen.x1, pen.y));
    pen.gap();
}


fn naval(pen: &mut Pen<'_, '_>, input: &Input<'_>) {
    let held = input.held;
    let detail = match &held.naval_detail {
        DetailState::Ready(detail) => detail,
        DetailState::Wanted | DetailState::Loading => return waiting(pen, None, false),
        DetailState::Missing(_) => return waiting(pen, Some(app_details::missing::BLANK_VALUE), false),
        DetailState::Failed(why) => return waiting(pen, Some(&format!("{} {why}", app_details::details::naval_battle::DETAIL_UNREAD)), true),
    };
    let hour = input.hour;
    let span = held.clock.as_ref().map(app_details::details::battle::Local::span);
    let settled = detail.settled(hour, span, input.as_of);
    let won = match detail.result_at(hour, settled, input.as_of) {
        NavalResultAt::AttackerWon => Some(0),
        NavalResultAt::DefenderWon => Some(1),
        _ => None,
    };
    let who = detail.countries_at(hour, settled, input.as_of);
    let names = names([&who[0].slots, &who[1].slots], input.countries);
    names_block(pen, &names, won);
    let figures = detail.figures_at(hour, settled, input.as_of);
    let sunk = [known(&figures[0].ships_sunk), known(&figures[1].ships_sunk)].map(|v| v.map(i64::from));
    hero(pen, SHIPS_SUNK, sunk, sunk.map(|value| shown(value, whole)));
    pen.rule(Key::of("battle numbers rule 1"), pen.y);
    pen.y += pen.c.battle_control_gap();
    pen.row(Key::of("battle row ic"), IC_LOST, [0, 1].map(|side| shown(known(&figures[side].ic_fixed5), fixed5)));
    pen.row(Key::of("battle row engaged"), SHIPS_ENGAGED, [0, 1].map(|side| shown(known(&figures[side].ships).map(i64::from), whole)));
    let convoys = [0, 1].map(|side| known(&figures[side].convoys));
    if convoys.iter().any(|count| count.is_some_and(|n| n > 0)) {
        pen.row(Key::of("battle row convoys"), CONVOYS, convoys.map(|value| shown(value.map(i64::from), whole)));
    }
    pen.gap();
    let rows = held.rows.rows();
    ships_chart(pen, held, detail, hour);
    damage_chart(pen, held, rows, &names, hour, detail.start_hour);
    sources(pen, held, rows, hour);
    ship_list(pen, held, rows, hour, Section::Sunk);
    ship_list(pen, held, rows, hour, Section::Damaged);
    fleet(pen, held, rows, hour, detail.start_hour);
    weather(pen, held, rows, hour);
}

fn ships_chart(pen: &mut Pen<'_, '_>, held: &Held, detail: &NavalBattleDetail, hour: i32) {
    let labels = vec![SHIPS_ENGAGED.to_owned(), SHIPS_SUNK.to_owned()];
    let chosen = held.chosen(Section::Ships).min(1);
    if !pen.fold(Section::Ships, SHIPS_ENGAGED, None, Some((&labels, chosen)), held.is_open(Section::Ships)) {
        return;
    }
    let all: Vec<Series> = (0..2)
        .map(|side| Series {
            colour: pen.sides[side],
            points: detail.reads.iter().filter(|read| read.hour <= hour).map(|read| (read.hour, if chosen == 0 { read.ships[side] } else { read.ships_sunk[side] }.map(f64::from))).collect(),
        })
        .collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(detail.start_hour + 1);
    let max = nice(all.iter().flat_map(|s| s.points.iter().filter_map(|p| p.1)).fold(0.0, f64::max));
    let plot = Plot { start: detail.start_hour, end, max, min: 0.0, percent: false, only: only(&all) };
    let area = chart_frame(pen, Section::Ships as u8, &plot);
    draw_lines(pen, Section::Ships as u8, area, &plot, &all);
    playhead(pen, Section::Ships as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Ships as u8, area, &plot, at);
        hover_dots(pen, Section::Ships as u8, area, &plot, &all, at);
        let lines = (0..2).map(|side| Line::Side(side, [ATTACKER, DEFENDER][side].to_owned(), at_hour(&all[side].points, at).map_or_else(|| BLANK_VALUE.to_owned(), |v| whole(v.round() as i64)))).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen)], hour_of(at)), subtitle: None, lines });
    }
    pen.gap();
}

fn lane_icon(lane: usize, c: &ChromeStyle) -> Option<Icon> {
    if lane == BOMBER_LANE {
        return Some(Icon { handle: Arc::from(dataset::art::sprite(BOMBER_SPRITE, "").handle.as_ref()), width: c.battle_lane_wide_width, height: c.battle_lane_icon_size, tinted: false });
    }
    lane_frame(lane).map(|frame| Icon { handle: Arc::from(dataset::art::sprite_frame(STAT_SPRITE, frame, "").handle.as_ref()), width: c.battle_lane_icon_size, height: c.battle_lane_icon_size, tinted: false })
}

fn lane_name(rows: &BattleRows, lane: usize) -> String {
    rows.lane_names.get(lane).cloned().flatten().map_or_else(|| native_naval::battle_ships::LANE_KEYS.get(lane).map_or_else(|| BLANK_VALUE.to_owned(), |key| (*key).to_owned()), |name| title_words(&name))
}

fn damage_chart(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, names: &Names, hour: i32, start: i32) {
    let side_name = |side: usize| names.lead[side].as_ref().map_or_else(|| [ATTACKER, DEFENDER][side].to_owned(), |country| country.name.clone());
    let labels = vec![format!("{DAMAGE_TO} {}", side_name(0)), format!("{DAMAGE_TO} {}", side_name(1))];
    let chosen = held.chosen(Section::Damage).min(1);
    if !pen.fold(Section::Damage, DAMAGE_TO, None, Some((&labels, chosen)), held.is_open(Section::Damage)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), matches!(held.rows, app_details::details::battle::RowsState::Failed(_))) };
    let side = usize::from(chosen);
    let hours: Vec<(i32, [i64; LANES])> = rows.naval.upto(hour).iter().filter_map(|held| held.sides.as_ref().ok().map(|sides| (held.hour, sides[side].received))).collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let totals: Vec<f64> = hours.iter().map(|(_, lanes)| fixed5_value(lanes.iter().sum::<i64>())).collect();
    let max = nice(totals.iter().copied().fold(0.0, f64::max));
    let one = totals.first().copied().filter(|first| totals.iter().all(|v| v == first));
    let plot = Plot { start, end, max, min: 0.0, percent: false, only: one };
    let area = chart_frame(pen, Section::Damage as u8, &plot);
    let colours: Vec<Color> = LANE_SERIES.iter().map(|&slot| series(pen.tokens, slot).with_alpha(pen.stack_opacity)).collect();
    let edge = pen.ink(ColourRole::GlassPanelFlat);
    if pen.visible(area.y0, area.y1) {
        for (at, window) in hours.windows(PAIR).enumerate() {
            let ((h0, lanes), (h1, _)) = (window[0], window[1]);
            let (x0, x1) = (x_of(area, &plot, f64::from(h0)).round(), x_of(area, &plot, f64::from(h1)).round());
            let mut base = 0.0;
            for lane in 0..5 {
                let value = fixed5_value(lanes[lane]);
                if value <= 0.0 {
                    continue;
                }
                let (y1, y0) = (y_of(area, &plot, base), y_of(area, &plot, base + value));
                pen.b.area(Key::of(("battle damage band", lane as u8, at as u32)), Area { x0, x1: x1.max(x0), top0: y0, top1: y0, bottom: y1 }, &AreaPaint::Solid(colours[lane]));
                pen.b.line(Key::of(("battle damage edge", lane as u8, at as u32)), (Point::new(x0, y0), Point::new(x1.max(x0), y0)), pen.stack_edge, edge);
                base += value;
            }
        }
    }
    playhead(pen, Section::Damage as u8, area, &plot, hour);
    let totals = hours.last().map_or([0; LANES], |(_, lanes)| *lanes);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Damage as u8, area, &plot, at);
        let lanes = hours.iter().take_while(|(h, _)| *h <= at).last().map_or([0; LANES], |(_, lanes)| *lanes);
        let lines = (0..5).filter(|&lane| lanes[lane] > 0).map(|lane| Line::Bar { label: lane_name(rows, lane), value: fixed5(lanes[lane]), share: 0.0, colour: series(pen.tokens, LANE_SERIES[lane]), icon: lane_icon(lane, pen.c) }).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[side], hour_of(at)), subtitle: None, lines });
    }
    let line = pen.c.battle_row_height;
    let mut x = pen.x0;
    let column = half(pen.width());
    for (n, lane) in (0..5).filter(|&lane| totals[lane] > 0).enumerate() {
        if n > 0 && n % pen.c.battle_legend_columns_count as usize == 0 {
            pen.y += line;
            x = pen.x0;
        }
        let top = pen.y;
        let mark = pen.c.battle_mark_size;
        if pen.visible(top, top + line) {
            let colour = series(pen.tokens, LANE_SERIES[lane]);
            pen.b.rect(Key::of(("battle damage key", lane as u8)), Rect::new(x, top + half(line - mark), x + mark, top + half(line + mark)), &RectStyle::fill(colour).radius(pen.c.battle_mark_radius));
        }
        let mut lx = x + mark + pen.c.battle_dot_size;
        if let Some(icon) = lane_icon(lane, pen.c) {
            pen.icon(Key::of(("battle damage icon", lane as u8)), &icon, lx, top, line);
            lx += icon.width + half(pen.c.battle_dot_size);
        }
        let name = lane_name(rows, lane);
        let w = pen.put(Key::of(("battle damage name", lane as u8)), &name, TypeRole::Body, ColourRole::TextSecondary, lx, top, line, Align::Start, None);
        pen.put(Key::of(("battle damage total", lane as u8)), &fixed5(totals[lane]), TypeRole::DataStrong, ColourRole::TextPrimary, lx + w + half(pen.c.battle_dot_size), top, line, Align::Start, None);
        x += column;
    }
    if totals.iter().any(|&total| total > 0) {
        pen.y += line;
    }
    pen.gap();
}

fn sources(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32) {
    if !pen.fold(Section::Sources, DAMAGE_BY_SOURCE, None, None, held.is_open(Section::Sources)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), false) };
    let latest = rows.naval.upto(hour).iter().rev().find_map(|held| held.sides.as_ref().ok().copied());
    let Some(sides) = latest else {
        return pen.note(Key::of("battle sources none"), BLANK_VALUE);
    };
    let most = (0..5).flat_map(|lane| [sides[0].received[lane], sides[1].received[lane]]).max().unwrap_or(1).max(1);
    let line = pen.c.battle_row_height;
    let label_w = pen.c.battle_row_label_width + pen.c.battle_lane_wide_width;
    let values = sides.map(|side| side.received.map(fixed5));
    let widest = values.iter().flatten().map(|value| pen.shape(value, TypeRole::FigureStrong, None).width.ceil()).fold(0.0_f32, f32::max);
    let value_w = pen.c.battle_source_value_width.max(widest + pen.c.battle_dot_size);
    for lane in (0..5).filter(|&lane| sides[0].received[lane] > 0 || sides[1].received[lane] > 0) {
        let top = pen.y;
        let mid = half(pen.x0 + pen.x1);
        let k = Key::of(("battle source", lane as u8));
        let colour = series(pen.tokens, LANE_SERIES[lane]);
        let [a, b] = [0, 1].map(|side| values[side][lane].clone());
        pen.put(k.child("a"), &a, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x0, top, line, Align::Start, None);
        pen.put(k.child("b"), &b, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x1, top, line, Align::End, None);
        let bar_h = pen.c.battle_bar_height;
        let left = Rect::new(pen.x0 + value_w, top + half(line - bar_h), mid - half(label_w), top + half(line + bar_h));
        let right = Rect::new(mid + half(label_w), left.y0, pen.x1 - value_w, left.y1);
        pen.bar(k.child("bar a"), left, sides[0].received[lane] as f32 / most as f32, colour, true);
        pen.bar(k.child("bar b"), right, sides[1].received[lane] as f32 / most as f32, colour, false);
        let name = lane_name(rows, lane);
        let icon = lane_icon(lane, pen.c);
        let name_w = pen.shape(&name, TypeRole::Body, None).width + icon.as_ref().map_or(0.0, |icon| icon.width + half(pen.c.battle_dot_size));
        let mut x = mid - half(name_w);
        if let Some(icon) = icon {
            pen.icon(k.child("icon"), &icon, x, top, line);
            x += icon.width + half(pen.c.battle_dot_size);
        }
        pen.put(k.child("name"), &name, TypeRole::Body, ColourRole::TextSecondary, x, top, line, Align::Start, None);
        pen.node(k, egui::accesskit::Role::Row, &name, Some(format!("{ATTACKER} {a}, {DEFENDER} {b}")), Rect::new(pen.x0, top, pen.x1, top + line));
        pen.y += line;
    }
    pen.gap();
}

fn hull(ship: &Ship, c: &ChromeStyle, large: bool) -> Option<Icon> {
    let sprite = ship.sprite.as_deref()?;
    let (width, height) = if large { (c.battle_hull_large_width, c.battle_hull_large_height) } else { (c.battle_hull_width, c.battle_hull_height) };
    Some(Icon { handle: Arc::from(dataset::art::sprite(&format!("{HULL_SPRITE}{sprite}"), "").handle.as_ref()), width, height, tinted: true })
}

fn ship_name(ship: &Ship) -> String {
    ship.name.clone().unwrap_or_else(|| if ship.convoy { CONVOY.to_owned() } else { BLANK_VALUE.to_owned() })
}

fn ship_list(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, section: Section) {
    let sunk = section == Section::Sunk;
    let lists: Option<Sides<Vec<&Ship>>> = rows.map(|rows| [0u8, 1].map(|side| if sunk { rows.naval.sunk(hour, side) } else { rows.naval.damaged(side) }));
    let count = lists.as_ref().map(|lists| whole((lists[0].len() + lists[1].len()) as i64));
    let title = if sunk { SHIPS_SUNK } else { SHIPS_DAMAGED };
    if !pen.fold(section, title, count, None, held.is_open(section)) {
        return;
    }
    let (Some(rows), Some(lists)) = (rows, lists) else { return waiting(pen, rows_note(held).as_deref(), false) };
    let line = pen.c.battle_list_row_height;
    for side in 0..2 {
        if lists[side].is_empty() {
            continue;
        }
        side_heading(pen, Key::of(("battle ships side", section as u8, side as u8)), side, &rows_side_name(side));
        let shown = pen.shown_rows(section, side as u8, LIST_ROWS);
        for (at, ship) in lists[side].iter().take(shown).enumerate() {
            let top = pen.y;
            let r = Rect::new(pen.x0, top, pen.x1, top + line);
            let k = Key::of(("battle ship", section as u8, side as u8, at));
            if pen.hovered(r) && pen.visible(top, top + line) {
                let band = pen.ink(pen.c.row_hover_band);
                pen.b.rect(k.child("hover"), r, &RectStyle::fill(band).radius(pen.c.battle_dot_size));
            }
            let mut x = pen.x0;
            if let Some(icon) = hull(ship, pen.c, false) {
                pen.icon(k.child("hull"), &icon, x, top, line);
            }
            x += pen.c.battle_hull_width + pen.c.battle_dot_size;
            let name = ship_name(ship);
            let sub = if sunk {
                [ship.sunk.map(short_hour), ship.sunk_by.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ")
            } else {
                ship.class.clone().unwrap_or_else(|| BLANK_VALUE.to_owned())
            };
            let right_w = pen.c.battle_ship_right_width;
            pen.put(k.child("name"), &name, TypeRole::DataStrong, ColourRole::TextPrimary, x, top + line * pen.c.battle_list_name_top_ratio, line * pen.c.battle_list_name_ratio, Align::Start, Some((pen.x1 - right_w - x).max(0.0)));
            pen.put(k.child("sub"), &sub, TypeRole::Label, ColourRole::TextSecondary, x, top + half(line), line * pen.c.battle_list_sub_ratio, Align::Start, Some((pen.x1 - right_w - x).max(0.0)));
            if sunk {
                mix_bar(pen, k.child("mix"), ship, Rect::new(pen.x1 - right_w + pen.c.battle_dot_size, top + half(line - pen.c.battle_bar_height), pen.x1, top + half(line + pen.c.battle_bar_height)));
            } else {
                let hp = format!("{} / {}", fixed5(ship.hit_points), fixed5(ship.maximum));
                pen.put(k.child("hp"), &hp, TypeRole::LabelStrong, ColourRole::TextPrimary, pen.x1, top + line * pen.c.battle_list_name_top_ratio, line * pen.c.battle_list_name_ratio, Align::End, None);
                let bar = Rect::new(pen.x1 - right_w + pen.c.battle_dot_size, top + line * pen.c.battle_list_bar_ratio, pen.x1, top + line * pen.c.battle_list_bar_ratio + pen.c.battle_bar_height - 1.0);
                pen.bar(k.child("hpbar"), bar, ship.hit_points as f32 / ship.maximum.max(1) as f32, pen.sides[side], false);
            }
            let rule = pen.ink(ColourRole::Hairline);
            if pen.visible(r.y1 - 1.0, r.y1) {
                pen.b.rect(k.child("rule"), Rect::new(r.x0, r.y1 - pen.c.control_stroke, r.x1, r.y1), &RectStyle::fill(rule));
            }
            pen.hits.push((r, Hit::Item(section, item_index(side, at))));
            pen.node(k, egui::accesskit::Role::Row, &name, Some(sub.clone()), r);
            if pen.hovered(r) {
                pen.card = Some(ship_card(pen, rows, ship, side, r));
            }
            pen.y += line;
        }
        if lists[side].len() > LIST_ROWS {
            pen.more(section, side as u8, lists[side].len() - LIST_ROWS);
        }
    }
    pen.gap();
}

fn rows_side_name(side: usize) -> String {
    [ATTACKER, DEFENDER][side].to_owned()
}


fn mix_bar(pen: &mut Pen<'_, '_>, key: Key, ship: &Ship, rect: Rect) {
    if !pen.visible(rect.y0, rect.y1) {
        return;
    }
    let total = ship.damage_taken().max(1);
    let track = pen.ink(ColourRole::FillControl);
    pen.b.rect(key.child("track"), rect, &RectStyle::fill(track).radius(half(rect.height())));
    let mut x = rect.x0;
    for lane in 0..5 {
        let w = rect.width() * ship.received[lane] as f32 / total as f32;
        if w <= 0.0 {
            continue;
        }
        let colour = series(pen.tokens, LANE_SERIES[lane]);
        pen.b.rect(key.child(("lane", lane as u8)), Rect::new(x, rect.y0, x + w, rect.y1), &RectStyle::fill(colour));
        x += w;
    }
}

fn ship_card(pen: &Pen<'_, '_>, rows: &BattleRows, ship: &Ship, side: usize, anchor: Rect) -> Card {
    let role = [ATTACKER, DEFENDER][side];
    let subtitle = ship.class.as_ref().map_or_else(|| role.to_owned(), |class| format!("{role} · {class}"));
    let mut lines = Vec::new();
    if ship.sunk.is_some() {
        lines.push(Line::Pair(HIT_POINTS.to_owned(), SUNK.to_owned()));
        lines.push(Line::Bar { label: ENTERED_WITH.to_owned(), value: format!("{} / {}", tenths(ship.entered), tenths(ship.maximum)), share: ship.entered as f32 / ship.maximum.max(1) as f32, colour: pen.ink(ColourRole::FillControlHover), icon: None });
    } else {
        lines.push(Line::Bar { label: HIT_POINTS.to_owned(), value: format!("{} / {}", tenths(ship.hit_points), tenths(ship.maximum)), share: ship.hit_points as f32 / ship.maximum.max(1) as f32, colour: pen.sides[side], icon: None });
    }
    lines.push(Line::Rule);
    lines.push(Line::Pair(DAMAGE_TAKEN.to_owned(), tenths(ship.damage_taken())));
    let total = ship.damage_taken().max(1);
    for lane in (0..5).filter(|&lane| ship.received[lane] > 0) {
        lines.push(Line::Bar { label: lane_name(rows, lane), value: tenths(ship.received[lane]), share: ship.received[lane] as f32 / total as f32, colour: series(pen.tokens, LANE_SERIES[lane]), icon: lane_icon(lane, pen.c) });
    }
    if !ship.damage_from.is_empty() {
        lines.push(Line::Rule);
        lines.push(Line::Heading(DAMAGED_BY.to_owned()));
        let mut from: Vec<_> = ship.damage_from.iter().collect();
        from.sort_by(|a, b| b.damage.cmp(&a.damage));
        let most = from.first().map_or(1, |entry| entry.damage.max(1));
        for entry in from.into_iter().take(SOURCE_SHIPS) {
            let source = rows.naval.source(entry.source);
            let name = source.map_or_else(|| BLANK_VALUE.to_owned(), ship_name);
            let colour = source.map_or(pen.sides[1 - side], |source| pen.sides[usize::from(source.side.min(1))]);
            lines.push(Line::Bar { label: name, value: tenths(entry.damage), share: entry.damage as f32 / most as f32, colour, icon: source.and_then(|source| hull(source, pen.c, false)) });
        }
    }
    if let Some(by) = &ship.sunk_by {
        lines.push(Line::Rule);
        lines.push(Line::Pair(SUNK_BY.to_owned(), by.clone()));
        if let Some(hour) = ship.sunk {
            lines.push(Line::Pair(SUNK_AT.to_owned(), short_hour(hour)));
        }
    }
    Card { anchor, icon: hull(ship, pen.c, true), title: ship_name(ship), subtitle: Some((subtitle, pen.sides[side])), lines }
}

fn fleet(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, start: i32) {
    let labels = vec![ORGANISATION.to_owned(), STRENGTH.to_owned()];
    let chosen = held.chosen(Section::Fleet).min(1);
    if !pen.fold(Section::Fleet, ORGANISATION, None, Some((&labels, chosen)), held.is_open(Section::Fleet)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), false) };
    let hours = rows.naval.upto(hour);
    let all: Vec<Series> = (0..2)
        .map(|side| Series {
            colour: pen.sides[side],
            points: hours.iter().filter(|held| held.sides.as_ref().is_ok_and(|sides| sides[0].ships + sides[1].ships > 0)).map(|held| (held.hour, held.sides.as_ref().ok().and_then(|sides| if chosen == 0 { sides[side].organisation_share() } else { sides[side].strength() }).map(|share| per_mille(share as i64)))).collect(),
        })
        .collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let plot = Plot { start, end, max: PERCENT, min: 0.0, percent: true, only: only(&all) };
    let area = chart_frame(pen, Section::Fleet as u8, &plot);
    draw_lines(pen, Section::Fleet as u8, area, &plot, &all);
    playhead(pen, Section::Fleet as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Fleet as u8, area, &plot, at);
        hover_dots(pen, Section::Fleet as u8, area, &plot, &all, at);
        let lines = (0..2).map(|side| Line::Side(side, [ATTACKER, DEFENDER][side].to_owned(), at_hour(&all[side].points, at).map_or_else(|| BLANK_VALUE.to_owned(), |v| widget_data::format::percent_text(v.round() as i64)))).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen)], hour_of(at)), subtitle: None, lines });
    }
    let fought: Vec<_> = hours.iter().filter_map(|held| held.sides.as_ref().ok()).filter(|sides| sides[0].ships + sides[1].ships > 0).collect();
    let (first, last) = (fought.first(), fought.last());
    let span = |share: fn(&native_naval::battle_ships::FleetSide) -> Option<i64>, side: usize| match (first.and_then(|s| share(&s[side])), last.and_then(|s| share(&s[side]))) {
        (Some(a), Some(b)) => format!("{} \u{2192} {}", percent(a), percent(b)),
        _ => BLANK_VALUE.to_owned(),
    };
    pen.row(Key::of("battle row fleet org"), ORGANISATION, [span(|s| s.organisation_share(), 0), span(|s| s.organisation_share(), 1)]);
    pen.row(Key::of("battle row fleet str"), STRENGTH, [span(|s| s.strength(), 0), span(|s| s.strength(), 1)]);
    let hp = |side: usize| last.map_or_else(|| BLANK_VALUE.to_owned(), |s| format!("{} / {}", fixed5(s[side].hit_points), fixed5(s[side].maximum)));
    pen.row(Key::of("battle row fleet hp"), HIT_POINTS, [hp(0), hp(1)]);
    pen.gap();
}

fn draw_card(pen: &mut Pen<'_, '_>, card: &Card, pane: Rect) {
    let c = pen.c;
    let pad = c.tooltip_pad_x;
    let line = c.battle_row_height;
    let marker = c.battle_mark_size + c.tooltip_mark_gap;
    let flag = c.battle_flag_width + c.tooltip_mark_gap;
    let measure = |label: &str, role| pen.text.width(label, &pen.tokens.type_scale.get(role));
    let pair = |label: &str, value: &str| {
        measure(label, TypeRole::Body) + if value.is_empty() { 0.0 } else { c.tooltip_value_gap + measure(value, TypeRole::DataStrong) }
    };
    let title = measure(&card.title, TypeRole::BodyStrong);
    let subtitle = card.subtitle.as_ref().map_or(0.0, |(text, _)| marker + measure(text, TypeRole::Label));
    let head_width = title.max(subtitle) + card.icon.as_ref().map_or(0.0, |icon| icon.width + c.battle_card_icon_gap);
    let widest = card.lines.iter().map(|item| match item {
        Line::Rule => 0.0,
        Line::Heading(label) => measure(label, TypeRole::Label),
        Line::Country(name, _) => flag + measure(name, TypeRole::Body),
        Line::Pair(label, value) => pair(label, value),
        Line::Side(_, label, value) => marker + pair(label, value),
        Line::Bar { label, value, icon, .. } => pair(label, value) + icon.as_ref().map_or(0.0, |icon| icon.width + c.tooltip_mark_gap),
    }).fold(head_width, f32::max);
    let width = (widest.ceil() + twice(pad)).min((pane.width() - twice(c.battle_dot_size)).max(0.0));
    let head = if card.icon.is_some() { c.battle_hull_large_height.max(twice(line)) } else if card.subtitle.is_some() { twice(line) } else { line };
    let body: f32 = card.lines.iter().map(|l| match l {
        Line::Rule => c.battle_dot_size,
        Line::Bar { share, .. } if *share > 0.0 => line + c.battle_bar_height,
        _ => line,
    }).sum();
    let parting = if card.lines.is_empty() { 0.0 } else { twice(c.tooltip_row_pad_y) };
    let height = twice(c.tooltip_pad_y) + head + parting + body;
    let room_above = card.anchor.y0 - pane.y0;
    let y = if room_above >= height + c.battle_dot_size { card.anchor.y0 - height - c.battle_dot_size } else { (card.anchor.y1 + c.battle_dot_size).min(pane.y1 - height).max(pane.y0) };
    let x0 = pane.x0 + c.battle_dot_size;
    let x = (card.anchor.centre().x - half(width)).clamp(x0, (pane.x1 - width - c.battle_dot_size).max(x0));
    let plate = Rect::new(x, y, x + width, y + height);
    let radius = pen.tokens.radius.get(c.tooltip_radius);
    pen.b.rect(Key::of("battle card ground"), plate, &RectStyle::fill(pen.ink(ColourRole::SurfaceCanvas)).radius(radius));
    crate::plate::plate(pen.b, Key::of("battle card plate"), plate, pen.tokens, radius, scene_style::FloatingSurface::Hover, true);
    let saved = (pen.x0, pen.x1, pen.view);
    pen.x0 = plate.x0 + pad;
    pen.x1 = plate.x1 - pad;
    pen.view = plate;
    let mut top = plate.y0 + c.tooltip_pad_y;
    let mut tx = pen.x0;
    if let Some(icon) = &card.icon {
        pen.icon(Key::of("battle card icon"), icon, tx, top, head);
        tx += icon.width + c.battle_card_icon_gap;
    }
    let title_h = if card.subtitle.is_some() { half(head) } else { head };
    pen.put(Key::of("battle card title"), &card.title, TypeRole::BodyStrong, c.overlay_ink, tx, top, title_h, Align::Start, Some((pen.x1 - tx).max(0.0)));
    if let Some((subtitle, colour)) = &card.subtitle {
        let mark = c.battle_mark_size;
        let sy = top + title_h;
        pen.b.rect(Key::of("battle card mark"), Rect::new(tx, sy + half(title_h - mark), tx + mark, sy + half(title_h + mark)), &RectStyle::fill(*colour).radius(pen.c.battle_mark_radius));
        pen.put(Key::of("battle card subtitle"), subtitle, TypeRole::Label, c.overlay_quiet_ink, tx + marker, sy, title_h, Align::Start, Some((pen.x1 - tx - marker).max(0.0)));
    }
    top += head + parting;
    if parting > 0.0 {
        let rule = pen.ink(c.divider_line);
        let y = top - half(parting);
        pen.b.rect(Key::of("battle card rule"), Rect::new(plate.x0, y, plate.x1, y + c.control_stroke), &RectStyle::fill(rule));
    }
    for (at, l) in card.lines.iter().enumerate() {
        let k = Key::of(("battle card line", at as u16));
        match l {
            Line::Rule => {
                let colour = pen.ink(c.overlay_edge);
                pen.b.rect(k, Rect::new(pen.x0, top + half(c.battle_dot_size), pen.x1, top + half(c.battle_dot_size) + c.control_stroke), &RectStyle::fill(colour));
                top += c.battle_dot_size;
            }
            Line::Heading(text) => {
                pen.put(k, text, TypeRole::Label, c.overlay_quiet_ink, pen.x0, top, line, Align::Start, None);
                top += line;
            }
            Line::Country(name, handle) => {
                if let Some(handle) = handle {
                    let icon = Icon { handle: Arc::clone(handle), width: c.battle_flag_width, height: c.battle_flag_height, tinted: false };
                    pen.icon(k.child("flag"), &icon, pen.x0, top, line);
                }
                pen.put(k, name, TypeRole::Body, c.overlay_ink, pen.x0 + flag, top, line, Align::Start, Some((pen.width() - flag).max(0.0)));
                top += line;
            }
            Line::Pair(label, value) | Line::Side(_, label, value) => {
                let mut lx = pen.x0;
                if let Line::Side(side, ..) = l {
                    let size = c.battle_mark_size;
                    let rect = Rect::from_size(lx, top + half(line - size), size, size);
                    pen.b.rect(k.child("side"), rect, &RectStyle::fill(pen.sides[*side]).radius(c.battle_mark_radius));
                    lx += marker;
                }
                let negative = value == SUNK;
                let used = pen.put(k.child("v"), value, TypeRole::DataStrong, if negative { c.negative_ink } else { c.overlay_ink }, pen.x1, top, line, Align::End, Some((pen.x1 - lx).max(0.0)));
                let room = pen.x1 - lx - used - if value.is_empty() { 0.0 } else { c.tooltip_value_gap };
                pen.put(k.child("l"), label, TypeRole::Body, c.overlay_quiet_ink, lx, top, line, Align::Start, Some(room.max(0.0)));
                top += line;
            }
            Line::Bar { label, value, share, colour, icon } => {
                let mut lx = pen.x0;
                if let Some(icon) = icon {
                    pen.icon(k.child("icon"), icon, lx, top, line);
                    lx += icon.width + c.tooltip_mark_gap;
                }
                let used = pen.put(k.child("v"), value, TypeRole::DataStrong, c.overlay_ink, pen.x1, top, line, Align::End, Some((pen.x1 - lx).max(0.0)));
                pen.put(k.child("l"), label, TypeRole::Body, c.overlay_quiet_ink, lx, top, line, Align::Start, Some((pen.x1 - lx - used - c.tooltip_value_gap).max(0.0)));
                top += line;
                if *share > 0.0 {
                    let bar = Rect::new(pen.x0, top, pen.x1, top + c.battle_bar_height - 1.0);
                    pen.bar(k.child("bar"), bar, *share, *colour, false);
                    top += c.battle_bar_height;
                }
            }
        }
    }
    (pen.x0, pen.x1, pen.view) = saved;
}

trait ControlGap {
    fn battle_control_gap(&self) -> f32;
}

impl ControlGap for ChromeStyle {
    fn battle_control_gap(&self) -> f32 {
        half(self.battle_dot_size)
    }
}



