use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_model::battle_link::BattleKind;
use game_model::land_battle::{ChartRun, FIXED5_DECIMALS, Figure, LandBattleCourse, ResultAt};
use game_model::naval_battle::{NavalBattleDetail, NavalResultAt};
use native_naval::battle_ships::{LANES, Ship};
use native_world::battle_weather;
use scene_marks::{Area, AreaPaint, ArtSize, ClipId, Color, Hatch, Key, Point, RampId, Rect, RectStyle, SceneBuilder, ShapedText, TextMeasure};
use scene_style::{ChromeStyle, ColourRole, Tokens, TypeRole};
use views::lanes::Swatch;
use widget_data::art::ArtAtlas;
use widget_data::{Fixed, Format};

use super::battle::{Country, Held, Hit, Section};
use super::battle_rows::BattleRows;
use super::land_battle::CourseState;
use super::naval_battle::DetailState;
use crate::missing::{BUSY, DASH};

pub const ATTACKER: &str = "Attacker";
pub const DEFENDER: &str = "Defender";
pub const WON: &str = "Won";
pub const CASUALTIES: &str = "Casualties";
pub const PER_DAY: &str = "Per Day";
pub const IC_LOST: &str = "IC Lost";
pub const MEN: &str = "Men";
pub const DIVISIONS: &str = "Divisions";
pub const DIVISIONS_JOINED: &str = "Divisions Joined";
pub const PROGRESS: &str = "Progress";
pub const SHIPS_SUNK: &str = "Ships Sunk";
pub const SHIPS_ENGAGED: &str = "Ships Engaged";
pub const SHIPS_DAMAGED: &str = "Ships Damaged";
pub const CONVOYS: &str = "Convoys";
pub const CONVOY: &str = "Convoy";
pub const EQUIPMENT_LOST: &str = "Equipment Lost";
pub const ORGANISATION: &str = "Organisation";
pub const STRENGTH: &str = "Strength";
pub const ORGANISATION_NOW: &str = "Organisation Now";
pub const STRENGTH_NOW: &str = "Strength Now";
pub const LOWEST_ORGANISATION: &str = "Lowest Organisation";
pub const REINFORCEMENTS: &str = "Reinforcements";
pub const DIVISIONS_COMMITTED: &str = "Divisions Committed";
pub const MOST_IN_RESERVE: &str = "Most In Reserve";
pub const ARRIVALS: &str = "Arrivals";
pub const TACTICS: &str = "Tactics";
pub const WEATHER: &str = "Weather";
pub const DAYS: &str = "Days";
pub const DAMAGE_BY_SOURCE: &str = "Damage By Source";
pub const DAMAGE_TO: &str = "Damage To";
pub const HIT_POINTS: &str = "Hit Points";
pub const DAMAGE_TAKEN: &str = "Damage Taken";
pub const DAMAGED_BY: &str = "Damaged By";
pub const SUNK_BY: &str = "Sunk By";
pub const SUNK: &str = "Sunk";
pub const ENTERED_WITH: &str = "Entered With";
pub const MORE: &str = "More";
pub const FEWER: &str = "Fewer";
const ITEMS_PER_SIDE: usize = 1 << 14;
pub const UNITS_LOST: &str = "Units Lost";
pub const SHARE_OF_IC: &str = "Share Of IC Lost";
pub const COURSE_UNREAD: &str = super::land_battle::COURSE_UNREAD;
pub const TRY_AGAIN: &str = super::land_battle::TRY_AGAIN;

const LIST_ROWS: usize = 4;
const EQUIPMENT_ROWS: usize = 3;
const TACTIC_ROWS: usize = 4;
const SOURCE_SHIPS: usize = 3;
const STAT_SPRITE: &str = "GFX_navalcombat_stats";
const STAT_FRAMES: [u32; 4] = [2, 3, 4, 6];
const BOMBER_SPRITE: &str = "GFX_navalcombat_air_icon_small_plane_naval_bomber_airframe";
const HULL_SPRITE: &str = "GFX_navalcombat_ship_icon_";
const LANE_SERIES: [u8; 5] = [0, 3, 4, 5, 1];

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
    pub nodes: Vec<crate::access::Node>,
    pub controls: Vec<crate::access::Control>,
    pub wants: Vec<(Arc<str>, ArtSize)>,
    pub folds: Vec<(Section, f32)>,
}

#[derive(Clone)]
enum Line {
    Pair(String, String),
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
    pointer: Option<[f32; 2]>,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<crate::access::Node>,
    wants: Vec<(Arc<str>, ArtSize)>,
    card: Option<Card>,
    sides: [Color; 2],
    overflow: Option<Section>,
    expanded: &'b BTreeSet<(Section, u8)>,
    menu: Option<Overflow>,
    kit: super::controls::Look<'b>,
    states: Vec<crate::access::Control>,
    clip: ClipId,
    shares: &'b BTreeMap<Section, f32>,
    heights: &'b BTreeMap<Section, f32>,
    folding: Option<(Section, f32, f32)>,
    measured: Vec<(Section, f32)>,
}

struct Overflow {
    section: Section,
    anchor: Rect,
    items: Vec<(u8, String)>,
    chosen: u8,
}

fn whole(value: i64) -> String {
    widget_data::format::format_shown(Fixed::integer(i128::from(value)), &Format::Integer).unwrap_or_else(|_| value.to_string())
}

fn fixed5(raw: i64) -> String {
    match Fixed::from_i64(raw, FIXED5_DECIMALS) {
        Ok(fixed) => widget_data::format::format_shown(fixed, &Format::Integer).unwrap_or_else(|_| whole(raw / 100_000)),
        Err(_) => whole(raw / 100_000),
    }
}

fn tenths(raw: i64) -> String {
    let tenths = (raw + raw.signum() * 5_000) / 10_000;
    format!("{}.{}", whole(tenths / 10), (tenths % 10).abs())
}

fn compact(value: f64) -> String {
    let n = value.round() as i64;
    widget_data::format::format_compact(Fixed::integer(i128::from(n)), &Format::Integer).map_or_else(|_| whole(n), |compact| compact.text)
}

fn percent(share: i64) -> String {
    format!("{}%", (share + 500) / 1_000)
}

fn day(hour: i32) -> String {
    widget_data::date::format_day(hour)
}

fn hour_of(hour: i32) -> String {
    widget_data::date::format_date_time(hour)
}

fn title_words(raw: &str) -> String {
    let named = raw.split([':', '$']).next().unwrap_or(raw);
    let trimmed = named.trim();
    let bare = trimmed.strip_prefix("By ").or_else(|| trimmed.strip_prefix("by ")).unwrap_or(trimmed);
    bare.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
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

    fn put(&mut self, key: Key, text: &str, role: TypeRole, ink: ColourRole, x: f32, top: f32, height: f32, align: f32, room: Option<f32>) -> f32 {
        let shaped = self.shape(text, role, room);
        let x = x - shaped.width * align;
        if self.visible(top, top + height) {
            let colour = self.ink(ink);
            self.b.text(key, Point::new(x, widget_data::ctx::baseline(top, height, &shaped)), &shaped, colour);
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
        let radius = rect.height() / 2.0;
        let track = self.ink(ColourRole::FillControl);
        self.b.rect(key.child("track"), rect, &RectStyle::fill(track).radius(radius));
        let filled = rect.width() * share.clamp(0.0, 1.0);
        if filled > 0.0 {
            let fill = if from_right { Rect::new(rect.x1 - filled, rect.y0, rect.x1, rect.y1) } else { Rect::new(rect.x0, rect.y0, rect.x0 + filled, rect.y1) };
            self.b.rect(key.child("fill"), fill, &RectStyle::fill(colour).radius(radius));
        }
    }

    fn icon(&mut self, key: Key, icon: &Icon, x: f32, top: f32, height: f32) {
        let rect = Rect::new(x, top + (height - icon.height) / 2.0, x + icon.width, top + (height + icon.height) / 2.0);
        if !self.visible(rect.y0, rect.y1) {
            return;
        }
        let size = widget_data::art::pixels(rect);
        let rect = widget_data::art::snapped(rect);
        let tint = if icon.tinted { self.ink(ColourRole::TextPrimary) } else { Color::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX) };
        match self.art.sprite(&icon.handle, size) {
            Some(id) => self.b.art(key, rect, id, 0.0, tint),
            None => self.wants.push((Arc::clone(&icon.handle), size)),
        }
    }

    fn hovered(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|[x, y]| x >= rect.x0 && x < rect.x1 && y >= rect.y0 && y < rect.y1 && y >= self.view.y0 && y < self.view.y1)
    }

    fn node(&mut self, key: Key, role: egui::accesskit::Role, name: &str, value: Option<String>, bounds: Rect) {
        self.nodes.push(crate::access::Node { key, parent: None, role, actionable: matches!(role, egui::accesskit::Role::Button | egui::accesskit::Role::Tab), name: name.to_owned(), value, bounds });
    }

    fn row(&mut self, key: Key, label: &str, values: [String; 2]) {
        let height = self.c.battle_row_height;
        let top = self.y;
        let room = (self.width() - self.c.battle_row_label_width) / 2.0;
        self.put(key.child("a"), &values[0], self.c.battle_row_font, ColourRole::TextPrimary, self.x0, top, height, 0.0, Some(room));
        self.put(key.child("b"), &values[1], self.c.battle_row_font, ColourRole::TextPrimary, self.x1, top, height, 1.0, Some(room));
        self.put(key.child("l"), label, TypeRole::Body, ColourRole::TextSecondary, (self.x0 + self.x1) / 2.0, top, height, 0.5, Some(self.c.battle_row_label_width));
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
        self.end_fold();
        let height = self.c.battle_fold_height;
        let top = self.y;
        self.rule(Key::of(("battle fold rule", section as u8)), top);
        let mid_h = height;
        let mut x = self.x0;
        if let Some((labels, chosen)) = segments {
            x = self.segments(section, labels, chosen, top, mid_h);
        } else {
            let w = self.put(Key::of(("battle fold title", section as u8)), title, self.c.battle_fold_font, ColourRole::TextPrimary, x, top, mid_h, 0.0, None);
            x += w;
            if let Some(count) = &count {
                x += self.c.battle_dot_size;
                let w = self.put(Key::of(("battle fold count", section as u8)), count, TypeRole::Data, ColourRole::TextTertiary, x, top, mid_h, 0.0, None);
                x += w;
            }
        }
        let chevron = self.c.battle_chevron_size;
        let chev = Rect::new(self.x1 - chevron, top + (mid_h - chevron) / 2.0, self.x1, top + (mid_h + chevron) / 2.0);
        if self.visible(chev.y0, chev.y1) {
            let colour = self.ink(ColourRole::TextTertiary);
            let icon = if open { widget_core::icons::Icon::ChevronDown } else { widget_core::icons::Icon::ChevronRight };
            widget_core::icons::draw_marks(self.b, Key::of(("battle fold chevron", section as u8)), chev, icon, colour);
        }
        let toggle = Rect::new(x.max(self.x0), top, self.x1, top + height);
        self.hits.push((toggle, Hit::Fold(section)));
        self.node(super::battle::key(Hit::Fold(section)), egui::accesskit::Role::Button, title, Some(if open { "Open".into() } else { "Closed".into() }), toggle);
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
        let h = c.tab_height.min(height - c.tab_track_pad * 2.0);
        let pad = c.tab_track_pad;
        let widths: Vec<f32> = labels.iter().map(|label| self.shape(label, c.tab_font, None).width + c.tab_pad_x * 2.0).collect();
        let room = (self.width() - c.battle_chevron_size - c.battle_dot_size * 2.0 - pad * 2.0).max(0.0);
        let span = |count: usize| widths[..count].iter().sum::<f32>() + c.tab_gap * count.saturating_sub(1) as f32;
        let tail_label = |kept: usize| if usize::from(chosen) >= kept { labels[usize::from(chosen)].clone() } else { MORE.to_owned() };
        let tail_width = |pen: &Self, label: &str| pen.shape(label, c.tab_font, None).width + c.tab_pad_x * 2.0 + c.battle_chevron_size;
        let mut kept = labels.len();
        if span(kept) > room {
            kept = (1..labels.len()).rev().find(|&k| span(k) + c.tab_gap + tail_width(&*self, &tail_label(k)) <= room).unwrap_or(0);
        }
        let tail = (kept < labels.len()).then(|| tail_label(kept));
        let tail_w = tail.as_ref().map_or(0.0, |label| tail_width(&*self, label));
        let joins = if tail.is_some() && kept > 0 { c.tab_gap } else { 0.0 };
        let total = span(kept) + joins + tail_w;
        let track = Rect::new(self.x0, top + (height - h) / 2.0 - pad, self.x0 + total + pad * 2.0, top + (height + h) / 2.0 + pad);
        let kit = self.kit;
        if self.visible(track.y0, track.y1) {
            super::controls::track(self.b, &kit, Key::of(("battle seg track", section as u8)), track);
        }
        let mut x = track.x0 + pad;
        for (at, label) in labels.iter().enumerate().take(kept) {
            let w = widths[at];
            let rect = Rect::new(x, track.y0 + pad, x + w, track.y1 - pad);
            let on = at as u8 == chosen;
            let hit = Hit::Segment(section, at as u8);
            if self.visible(rect.y0, rect.y1) {
                let (_, state) = super::controls::segment(self.b, &kit, &super::controls::Segment { key: super::battle::key(hit), rect, label, name: label, selected: on, enabled: true, hovered: self.hovered(rect), focused: false });
                self.states.push(state);
            }
            self.hits.push((rect, hit));
            self.node(super::battle::key(hit), egui::accesskit::Role::Tab, label, on.then(|| "selected".to_owned()), rect);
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
                let (_, state) = super::controls::segment(self.b, &kit, &super::controls::Segment { key: Key::of(("battle seg tail", section as u8)), rect, label: "", name: &label, selected: on, enabled: true, hovered: open || self.hovered(rect), focused: false });
                self.states.push(state);
            }
            self.put(Key::of(("battle seg tail label", section as u8)), &label, c.tab_font, ink, rect.x0 + text_w / 2.0, rect.y0, rect.height(), 0.5, Some(text_w));
            let cx = rect.x1 - c.tab_pad_x - chevron / 2.0;
            let chev = Rect::new(cx - chevron / 2.0, rect.y0 + (rect.height() - chevron) / 2.0, cx + chevron / 2.0, rect.y0 + (rect.height() + chevron) / 2.0);
            if self.visible(chev.y0, chev.y1) {
                let colour = self.ink(ink);
                widget_core::icons::draw_marks(self.b, Key::of(("battle seg chevron", section as u8)), chev, widget_core::icons::Icon::ChevronDown, colour);
            }
            let hit = Hit::Overflow(section);
            self.hits.push((rect, hit));
            self.node(super::battle::key(hit), egui::accesskit::Role::ComboBox, &label, Some(if open { "expanded" } else { "collapsed" }.to_owned()), rect);
            if open {
                self.menu = Some(Overflow { section, anchor: rect, items: labels.iter().enumerate().skip(kept).map(|(at, label)| (at as u8, label.clone())).collect(), chosen });
            }
        }
        track.x1
    }

    fn more(&mut self, section: Section, side: u8, hidden: usize) {
        let height = self.c.battle_row_height;
        let open = self.expanded.contains(&(section, side));
        let label = if open { FEWER.to_owned() } else { format!("{} {MORE}", whole(hidden as i64)) };
        let hit = Hit::More(section, side);
        let shaped = self.shape(&label, TypeRole::Body, None);
        let rect = Rect::new(self.x0, self.y, self.x0 + shaped.width + self.c.tab_pad_x, self.y + height);
        let ink = if self.hovered(rect) { ColourRole::TextPrimary } else { ColourRole::TextTertiary };
        self.put(super::battle::key(hit), &label, TypeRole::Body, ink, self.x0, self.y, height, 0.0, None);
        self.hits.push((rect, hit));
        self.node(super::battle::key(hit), egui::accesskit::Role::Button, &label, Some(if open { "expanded" } else { "collapsed" }.to_owned()), rect);
        self.y += height;
    }

    fn shown_rows(&self, section: Section, side: u8, rows: usize) -> usize {
        if self.expanded.contains(&(section, side)) { usize::MAX } else { rows }
    }

    fn note(&mut self, key: Key, text: &str) {
        let height = self.c.battle_row_height;
        self.put(key, text, TypeRole::Body, ColourRole::TextTertiary, self.x0, self.y, height, 0.0, Some(self.width()));
        self.y += height;
    }

    fn gap(&mut self) {
        self.y += self.c.battle_dot_size;
    }
}

pub fn side_colours(tokens: &Tokens) -> [Color; 2] {
    let attacker = tokens.series.slot(1).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Warning).into());
    let defender = tokens.series.slot(0).map(Into::into).unwrap_or_else(|| tokens.colour(ColourRole::Accent).into());
    [attacker, defender]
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
        sides: side_colours(tokens),
        overflow: held.overflow,
        expanded: &held.expanded,
        menu: None,
        kit: super::controls::Look { tokens, styles: &styles, text },
        states: Vec::new(),
        clip,
        shares: &held.fold_shares,
        heights: &held.fold_heights,
        folding: None,
        measured: Vec::new(),
    };
    let start = pen.y;
    match held.kind {
        BattleKind::Land => land(&mut pen, input),
        BattleKind::Naval => naval(&mut pen, input),
    }
    pen.end_fold();
    let content_height = pen.y - start + c.battle_pane_pad_top + c.battle_pane_pad_bottom;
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
    let widest = menu.items.iter().map(|(_, label)| pen.shape(label, c.button_font, None).width).fold(0.0_f32, f32::max);
    let width = (widest + (pad + c.widget_menu_row_pad_x) * 2.0 + c.widget_menu_icon_size + c.tab_gap).max(c.widget_menu_min_width).min(view.width());
    let height = pad * 2.0 + row * menu.items.len() as f32;
    let x0 = menu.anchor.x0.min(view.x1 - width).max(view.x0);
    let below = menu.anchor.y1 + c.tab_track_pad;
    let y0 = if below + height <= view.y1 { below } else { (menu.anchor.y0 - c.tab_track_pad - height).max(view.y0) };
    let rect = Rect::new(x0, y0, x0 + width, y0 + height);
    super::plate(pen.b, Key::of(("battle overflow menu", menu.section as u8)), rect, pen.tokens, pen.tokens.radius.get(c.overlay_radius), true);
    pen.hits.push((rect, Hit::Pane));
    let kit = pen.kit;
    let mut y = y0 + pad;
    for (at, label) in &menu.items {
        let r = Rect::new(x0 + pad, y, x0 + width - pad, y + row);
        let on = *at == menu.chosen;
        let hit = Hit::Segment(menu.section, *at);
        let (_, state) = super::controls::row(pen.b, &kit, &super::controls::Row { key: Key::of(("battle overflow row", menu.section as u8, *at)), rect: r, label, selected: on, hovered: pen.hovered(r), focused: false });
        pen.states.push(state);
        pen.hits.push((r, hit));
        pen.node(super::battle::key(hit), egui::accesskit::Role::MenuItemRadio, label, on.then(|| "selected".to_owned()), r);
        y += row;
    }
}

struct Names {
    lead: [Option<Country>; 2],
    more: [usize; 2],
    all: [Vec<String>; 2],
    flags: [Vec<Option<Arc<str>>>; 2],
}

fn names(slots: [&[u32]; 2], countries: &dyn Fn(u32) -> Option<Country>) -> Names {
    let resolved: [Vec<Country>; 2] = slots.map(|slots| slots.iter().map(|&slot| countries(slot).unwrap_or(Country { name: format!("{DASH} {slot}"), art: None })).collect());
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
    for side in 0..2 {
        let right = side == 1;
        let dir = if right { -1.0 } else { 1.0 };
        let mut x = if right { pen.x1 } else { pen.x0 };
        let flags = names.flags[side].iter().take(3).cloned().collect::<Vec<_>>();
        for (at, flag) in flags.iter().enumerate() {
            let w = c.battle_flag_width;
            let fx = if right { x - w } else { x };
            if let Some(handle) = flag {
                let icon = Icon { handle: Arc::clone(handle), width: w, height: c.battle_flag_height, tinted: false };
                pen.icon(Key::of(("battle flag", side as u8, at as u8)), &icon, fx, top, line);
            }
            x += dir * (w + c.battle_dot_size / 2.0);
        }
        let name = names.lead[side].as_ref().map_or(DASH, |country| country.name.as_str());
        let room = (pen.width() / 2.0 - (x - if right { pen.x1 } else { pen.x0 }).abs() - c.battle_split_label_width).max(0.0);
        let w = pen.put(Key::of(("battle side name", side as u8)), name, TypeRole::BodyStrong, ColourRole::TextPrimary, x, top, line, if right { 1.0 } else { 0.0 }, Some(room));
        x += dir * (w + c.battle_dot_size / 2.0);
        if names.more[side] > 0 {
            let more = format!("+{}", names.more[side]);
            pen.put(Key::of(("battle side more", side as u8)), &more, TypeRole::Data, ColourRole::TextTertiary, x, top, line, if right { 1.0 } else { 0.0 }, None);
        }
        let role_top = top + line;
        let mut x = if right { pen.x1 } else { pen.x0 };
        let mark = c.battle_mark_size;
        let mark_rect = if right { Rect::new(x - mark, role_top + (line - mark) / 2.0, x, role_top + (line + mark) / 2.0) } else { Rect::new(x, role_top + (line - mark) / 2.0, x + mark, role_top + (line + mark) / 2.0) };
        if pen.visible(mark_rect.y0, mark_rect.y1) {
            let colour = pen.sides[side];
            let radius = mark / 4.0;
            pen.b.rect(Key::of(("battle side mark", side as u8)), mark_rect, &RectStyle::fill(colour).radius(radius));
        }
        x += dir * (mark + c.battle_dot_size / 2.0);
        let role = if right { DEFENDER } else { ATTACKER };
        let w = pen.put(Key::of(("battle side role", side as u8)), role, TypeRole::Body, ColourRole::TextSecondary, x, role_top, line, if right { 1.0 } else { 0.0 }, None);
        x += dir * (w + c.battle_dot_size);
        if won == Some(side) {
            pen.put(Key::of(("battle side won", side as u8)), WON, TypeRole::DataStrong, ColourRole::TextPrimary, x, role_top, line, if right { 1.0 } else { 0.0 }, None);
        }
        let bounds = Rect::new(if right { (pen.x0 + pen.x1) / 2.0 } else { pen.x0 }, top, if right { pen.x1 } else { (pen.x0 + pen.x1) / 2.0 }, top + line * 2.0);
        let mut value = names.all[side].join(", ");
        if won == Some(side) {
            value = format!("{value}; {WON}");
        }
        pen.node(Key::of(("battle side access", side as u8)), egui::accesskit::Role::Group, role, Some(value), bounds);
        if names.more[side] > 0 && pen.hovered(bounds) {
            pen.card = Some(Card { anchor: bounds, icon: None, title: role.to_owned(), subtitle: None, lines: names.all[side].iter().map(|name| Line::Pair(name.clone(), String::new())).collect() });
        }
    }
    pen.y += line * 2.0 + c.battle_dot_size / 2.0;
}

fn hero(pen: &mut Pen<'_, '_>, label: &str, values: [Option<i64>; 2], shown: [String; 2]) {
    let c = pen.c;
    let height = c.battle_hero_height;
    let top = pen.y;
    let room = pen.width() * 0.3;
    let wa = pen.put(Key::of("battle hero a"), &shown[0], c.battle_hero_font, ColourRole::TextPrimary, pen.x0, top, height, 0.0, Some(room));
    let wb = pen.put(Key::of("battle hero b"), &shown[1], c.battle_hero_font, ColourRole::TextPrimary, pen.x1, top, height, 1.0, Some(room));
    let mid = Rect::new(pen.x0 + wa + c.battle_dot_size * 2.0, top, pen.x1 - wb - c.battle_dot_size * 2.0, top + height);
    let label_h = height / 2.0;
    pen.put(Key::of("battle hero label"), label, TypeRole::Body, ColourRole::TextSecondary, (mid.x0 + mid.x1) / 2.0, top, label_h, 0.5, Some(mid.width()));
    if let [Some(a), Some(b)] = values
        && a + b > 0
    {
        let share = a as f64 / (a + b) as f64;
        let split_top = top + label_h;
        let sw = c.battle_split_label_width;
        let pa = format!("{}%", (share * 100.0).round() as i64);
        let pb = format!("{}%", 100 - (share * 100.0).round() as i64);
        pen.put(Key::of("battle hero pa"), &pa, TypeRole::LabelStrong, ColourRole::TextSecondary, mid.x0, split_top, label_h, 0.0, Some(sw));
        pen.put(Key::of("battle hero pb"), &pb, TypeRole::LabelStrong, ColourRole::TextSecondary, mid.x1, split_top, label_h, 1.0, Some(sw));
        let bar = Rect::new(mid.x0 + sw, split_top + (label_h - c.battle_split_height) / 2.0, (mid.x1 - sw).max(mid.x0 + sw), split_top + (label_h + c.battle_split_height) / 2.0);
        if pen.visible(bar.y0, bar.y1) {
            let cut = bar.x0 + bar.width() * share as f32;
            let radius = c.battle_split_height / 3.0;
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
    pen.y += height + c.battle_dot_size / 2.0;
}

fn known<T: Copy>(figure: &Figure<T>) -> Option<T> {
    match figure {
        Figure::Known { value, .. } => Some(*value),
        Figure::Missing(_) => None,
    }
}

fn shown<T: Copy>(figure: Option<T>, fmt: impl Fn(T) -> String) -> String {
    figure.map_or_else(|| DASH.to_owned(), fmt)
}

fn waiting(pen: &mut Pen<'_, '_>, why: Option<&str>, retry: bool) {
    let message = why.unwrap_or(BUSY).to_owned();
    pen.note(Key::of("battle pane note"), &message);
    if retry {
        let h = pen.c.battle_retry_height;
        let w = pen.c.battle_retry_width;
        let r = Rect::new(pen.x0, pen.y, pen.x0 + w, pen.y + h);
        let band = pen.ink(pen.c.button_band);
        let radius = pen.tokens.radius.get(pen.c.control_radius);
        pen.b.rect(Key::of("battle retry band"), r, &RectStyle::fill(band).radius(radius));
        pen.put(Key::of("battle retry label"), TRY_AGAIN, pen.c.button_font, pen.c.button_ink, r.x0 + w / 2.0, r.y0, h, 0.5, None);
        pen.hits.push((r, Hit::Retry));
        pen.node(super::battle::key(Hit::Retry), egui::accesskit::Role::Button, TRY_AGAIN, None, r);
        pen.y += h;
    }
}

fn land(pen: &mut Pen<'_, '_>, input: &Input<'_>) {
    let held = input.held;
    let course = match &held.land_course {
        CourseState::Ready(course) => course,
        CourseState::Wanted | CourseState::Loading => return waiting(pen, None, false),
        CourseState::Missing(_) => return waiting(pen, Some(crate::missing::NOT_RECORDED), false),
        CourseState::Failed(why) => return waiting(pen, Some(&format!("{COURSE_UNREAD} {why}")), true),
    };
    let hour = input.hour;
    let span = held.clock.as_ref().map(super::battle::Local::span);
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
    let elapsed = f64::from((hour - course.start_hour).max(0)) / 24.0;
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
    let chosen = held.chosen(Section::Course).min(4);
    if pen.fold(Section::Course, CASUALTIES, None, Some((&labels, chosen)), held.is_open(Section::Course)) {
        course_chart(pen, course, rows, chosen, hour);
    }
    equipment(pen, course, held, hour, settled, input.as_of);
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
}

#[derive(Clone)]
struct Series {
    colour: Color,
    points: Vec<(i32, Option<f64>)>,
}

fn steps(runs: &[ChartRun]) -> Vec<(i32, Option<f64>)> {
    let mut out = Vec::new();
    for run in runs {
        if run.break_before {
            out.push((run.first_hour, None));
        }
        out.push((run.first_hour, Some(run.value as f64)));
        out.push((run.last_hour, Some(run.value as f64)));
    }
    out
}

fn nice(max: f64) -> f64 {
    if max <= 0.0 {
        return 1.0;
    }
    let power = 10f64.powf(max.log10().floor());
    for step in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0] {
        if step * power >= max {
            return step * power;
        }
    }
    10.0 * power
}

fn chart_frame(pen: &mut Pen<'_, '_>, key: u8, plot: &Plot) -> Rect {
    let c = pen.c;
    let axis = c.battle_axis_width;
    let foot = c.battle_row_height;
    let top = pen.y + c.battle_dot_size;
    let area = Rect::new(pen.x0 + axis, top, pen.x1, top + c.battle_plot_height);
    let label = |value: f64| if plot.percent { format!("{}%", value.round() as i64) } else { compact(value) };
    for (at, frac) in [0.0f32, 0.5, 1.0].into_iter().enumerate() {
        let value = plot.min + (plot.max - plot.min) * f64::from(frac);
        let y = area.y1 - area.height() * frac;
        pen.put(Key::of(("battle chart y", key, at as u8)), &label(value), TypeRole::Label, ColourRole::TextTertiary, area.x0 - c.battle_dot_size, y - foot / 2.0, foot, 1.0, Some(axis));
        if pen.visible(y, y + c.control_stroke) {
            let colour = pen.ink(ColourRole::Hairline);
            pen.b.rect(Key::of(("battle chart grid", key, at as u8)), Rect::new(area.x0, y, area.x1, y + c.control_stroke), &RectStyle::fill(colour));
        }
    }
    let mid = plot.start + (plot.end - plot.start) / 2;
    for (at, (hour, align)) in [(plot.start, 0.0), (mid, 0.5), (plot.end, 1.0)].into_iter().enumerate() {
        let x = area.x0 + area.width() * align;
        pen.put(Key::of(("battle chart x", key, at as u8)), &day(hour), TypeRole::Label, ColourRole::TextTertiary, x, area.y1, foot, align, None);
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
    pen.b.dashed(Key::of(("battle chart hover", key)), (Point::new(x, area.y0), Point::new(x, area.y1)), pen.c.control_stroke, colour, (3.0, 3.0), 0.0);
}

fn at_hour(points: &[(i32, Option<f64>)], hour: i32) -> Option<f64> {
    points.iter().take_while(|(at, _)| *at <= hour).last().and_then(|(_, value)| *value)
}

fn course_chart(pen: &mut Pen<'_, '_>, course: &LandBattleCourse, rows: Option<&BattleRows>, chosen: u8, hour: i32) {
    let end = course.end_hour.unwrap_or(hour).max(hour).max(course.start_hour + 1);
    let upto = hour;
    let (all, percent): (Vec<Series>, bool) = match chosen {
        0 => (course.casualty_series(upto).iter().enumerate().map(|(side, runs)| Series { colour: pen.sides[side], points: steps(runs) }).collect(), false),
        1 => {
            let daily = |side: usize| -> Vec<(i32, Option<f64>)> {
                let mut out = Vec::new();
                let mut prev = 0_i64;
                let mut day_start = course.start_hour;
                let mut sum = 0_i64;
                for read in course.reads.iter().filter(|read| read.hour <= upto) {
                    let Ok(value) = read.manpower[side] else { continue };
                    while read.hour >= day_start + 24 {
                        out.push((day_start, Some(sum as f64)));
                        out.push((day_start + 23, Some(sum as f64)));
                        day_start += 24;
                        sum = 0;
                    }
                    sum += (value - prev).max(0);
                    prev = value;
                }
                out.push((day_start, Some(sum as f64)));
                out.push((upto.max(day_start), Some(sum as f64)));
                out
            };
            ((0..2).map(|side| Series { colour: pen.sides[side], points: daily(side) }).collect(), false)
        }
        2 => {
            let men = |side: usize| -> Vec<(i32, Option<f64>)> {
                course.runs.iter().filter(|run| run.first_hour <= upto).flat_map(|run| {
                    let value = run.men[side].as_ref().ok().map(|&men| men as f64);
                    [(run.first_hour, value), (run.last_hour.min(upto), value)]
                }).collect()
            };
            ((0..2).map(|side| Series { colour: pen.sides[side], points: men(side) }).collect(), false)
        }
        3 => (course.division_series(upto).iter().enumerate().map(|(side, runs)| Series { colour: pen.sides[side], points: steps(runs) }).collect(), false),
        _ => {
            let points: Vec<(i32, Option<f64>)> = rows.map(|rows| rows.land.upto(upto).iter().map(|held| (held.hour, held.progress.as_ref().ok().map(|&p| p as f64 / 1_000.0))).collect()).unwrap_or_default();
            (vec![Series { colour: pen.sides[0], points }], true)
        }
    };
    let max = if percent { 100.0 } else { nice(all.iter().flat_map(|s| s.points.iter().filter_map(|p| p.1)).fold(0.0, f64::max)) };
    let plot = Plot { start: course.start_hour, end, max, min: 0.0, percent };
    let area = chart_frame(pen, Section::Course as u8, &plot);
    if percent {
        progress_bands(pen, area, &plot, &all[0].points);
    }
    draw_lines(pen, Section::Course as u8, area, &plot, &all);
    if percent {
        let mid = y_of(area, &plot, 50.0);
        let colour = pen.ink(ColourRole::TextTertiary);
        pen.b.dashed(Key::of("battle progress half"), (Point::new(area.x0, mid), Point::new(area.x1, mid)), pen.c.control_stroke, colour, (4.0, 3.0), 0.0);
        withheld(pen, area, &plot, rows, upto);
    }
    playhead(pen, Section::Course as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, upto) {
        hover_line(pen, Section::Course as u8, area, &plot, at);
        let labels = [CASUALTIES, PER_DAY, MEN, DIVISIONS, PROGRESS];
        let fmt = |value: Option<f64>| value.map_or_else(|| DASH.to_owned(), |v| if percent { format!("{}%", v.round() as i64) } else { whole(v.round() as i64) });
        let mut lines = Vec::new();
        if percent {
            lines.push(Line::Pair(ATTACKER.to_owned(), fmt(at_hour(&all[0].points, at))));
            if let Some(forces) = rows.and_then(|rows| rows.land.last_at(at)).and_then(|held| held.sides.as_ref().ok()) {
                for (side, role) in [ATTACKER, DEFENDER].iter().enumerate() {
                    let value = forces[side].organisation.as_ref().map_or_else(|_| DASH.to_owned(), |&org| fixed5(org));
                    lines.push(Line::Pair(format!("{role} {ORGANISATION}"), value));
                }
            }
        } else {
            for (side, role) in [ATTACKER, DEFENDER].iter().enumerate() {
                lines.push(Line::Pair((*role).to_owned(), fmt(at_hour(&all[side].points, at))));
            }
        }
        pen.card = Some(Card { anchor: Rect::new(x_of(area, &plot, f64::from(at)), area.y0, x_of(area, &plot, f64::from(at)) + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen.min(4))], hour_of(at)), subtitle: None, lines });
    }
}

fn progress_bands(pen: &mut Pen<'_, '_>, area: Rect, plot: &Plot, points: &[(i32, Option<f64>)]) {
    if !pen.visible(area.y0, area.y1) {
        return;
    }
    let (ca, cb) = (pen.sides[0].with_alpha(0.22), pen.sides[1].with_alpha(0.22));
    for (at, window) in points.windows(2).enumerate() {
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

fn equipment(pen: &mut Pen<'_, '_>, course: &LandBattleCourse, held: &Held, hour: i32, settled: bool, as_of: i32) {
    let eq = course.equipment_at(hour, settled, as_of);
    let designs = eq.as_ref().map(|eq| eq.sides.iter().filter_map(|side| side.as_ref().ok()).map(Vec::len).sum::<usize>());
    if !pen.fold(Section::Equipment, EQUIPMENT_LOST, designs.map(|n| whole(n as i64)), None, held.is_open(Section::Equipment)) {
        return;
    }
    let Some(eq) = eq else {
        pen.note(Key::of("battle eq none"), DASH);
        return;
    };
    for side in 0..2 {
        let role = [ATTACKER, DEFENDER][side];
        let line = pen.c.battle_row_height;
        side_heading(pen, Key::of(("battle eq side", side as u8)), side, role);
        let Ok(list) = &eq.sides[side] else {
            pen.note(Key::of(("battle eq missing", side as u8)), DASH);
            continue;
        };
        let mut by_ic: Vec<_> = list.iter().collect();
        by_ic.sort_by(|a, b| b.ic_fixed5.unwrap_or(0).cmp(&a.ic_fixed5.unwrap_or(0)).then(b.amount_raw.cmp(&a.amount_raw)));
        let total_ic: i64 = by_ic.iter().filter_map(|item| item.ic_fixed5).sum();
        let bar = Rect::new(pen.x0, pen.y + (line - pen.c.battle_bar_height) / 2.0, pen.x1, pen.y + (line + pen.c.battle_bar_height) / 2.0);
        if total_ic > 0 && pen.visible(bar.y0, bar.y1) {
            let mut x = bar.x0;
            for (at, item) in by_ic.iter().take(EQUIPMENT_ROWS).enumerate() {
                let w = bar.width() * item.ic_fixed5.unwrap_or(0) as f32 / total_ic as f32;
                let colour = pen.sides[side].with_alpha(1.0 - at as f32 * 0.25);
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
            let ic = item.ic_fixed5.map_or_else(|| DASH.to_owned(), fixed5);
            let k = Key::of(("battle eq row", side as u8, at));
            let w_ic = pen.c.battle_axis_width * 2.0;
            pen.put(k.child("ic"), &ic, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x1, top, line, 1.0, Some(w_ic));
            pen.put(k.child("units"), &units, TypeRole::Figure, ColourRole::TextSecondary, pen.x1 - w_ic, top, line, 1.0, Some(w_ic));
            pen.put(k.child("name"), &item.name, TypeRole::Body, ColourRole::TextPrimary, pen.x0, top, line, 0.0, Some((pen.width() - w_ic * 2.0).max(0.0)));
            pen.hits.push((r, Hit::Item(Section::Equipment, item_index(side, at))));
            pen.node(k, egui::accesskit::Role::Row, &item.name, Some(format!("{UNITS_LOST} {units}, {IC_LOST} {ic}")), r);
            if pen.hovered(r) {
                let share = item.ic_fixed5.filter(|_| total_ic > 0).map(|ic| ic as f32 / total_ic as f32);
                let mut lines = vec![Line::Pair(UNITS_LOST.to_owned(), units.clone()), Line::Pair(IC_LOST.to_owned(), ic.clone())];
                if let Some(share) = share {
                    lines.push(Line::Bar { label: SHARE_OF_IC.to_owned(), value: format!("{}%", (share * 100.0).round() as i64), share, colour: pen.sides[side], icon: None });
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
        pen.b.rect(key.child("mark"), Rect::new(pen.x0, top + (line - mark) / 2.0, pen.x0 + mark, top + (line + mark) / 2.0), &RectStyle::fill(colour).radius(mark / 4.0));
    }
    pen.put(key, label, TypeRole::Body, ColourRole::TextSecondary, pen.x0 + mark + pen.c.battle_dot_size, top, line, 0.0, None);
    pen.y += line;
}

fn forces(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, start: i32) {
    let labels = vec![ORGANISATION.to_owned(), STRENGTH.to_owned()];
    let chosen = held.chosen(Section::Forces).min(1);
    if !pen.fold(Section::Forces, ORGANISATION, None, Some((&labels, chosen)), held.is_open(Section::Forces)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), matches!(held.rows, super::battle::RowsState::Failed(_))) };
    let hours = rows.land.upto(hour);
    let pick = |side: &native_land::battle_forces::SideHour| -> Option<f64> {
        let value = if chosen == 0 { &side.organisation } else { &side.strength };
        value.as_ref().ok().map(|&v| v as f64 / 100_000.0)
    };
    let all: Vec<Series> = (0..2).map(|side| Series { colour: pen.sides[side], points: hours.iter().map(|held| (held.hour, held.sides.as_ref().ok().and_then(|sides| pick(&sides[side])))).collect() }).collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let max = nice(all.iter().flat_map(|s| s.points.iter().filter_map(|p| p.1)).fold(0.0, f64::max));
    let plot = Plot { start, end, max, min: 0.0, percent: false };
    let area = chart_frame(pen, Section::Forces as u8, &plot);
    draw_lines(pen, Section::Forces as u8, area, &plot, &all);
    playhead(pen, Section::Forces as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Forces as u8, area, &plot, at);
        let lines = (0..2).map(|side| Line::Pair([ATTACKER, DEFENDER][side].to_owned(), at_hour(&all[side].points, at).map_or_else(|| DASH.to_owned(), |v| whole(v.round() as i64)))).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen)], hour_of(at)), subtitle: None, lines });
    }
    let now = rows.land.last_at(hour).and_then(|held| held.sides.as_ref().ok());
    let value = |side: usize, strength: bool| now.and_then(|sides| if strength { sides[side].strength.as_ref().ok() } else { sides[side].organisation.as_ref().ok() }).map_or_else(|| DASH.to_owned(), |&v| fixed5(v));
    pen.row(Key::of("battle row org now"), ORGANISATION_NOW, [value(0, false), value(1, false)]);
    pen.row(Key::of("battle row str now"), STRENGTH_NOW, [value(0, true), value(1, true)]);
    let low = |side: usize| rows.land.lowest_organisation(hour, side).map_or_else(|| DASH.to_owned(), |low| format!("{} · {}", fixed5(low.value), short_day(low.hour)));
    pen.row(Key::of("battle row org low"), LOWEST_ORGANISATION, [low(0), low(1)]);
    pen.gap();
}

fn short_day(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(date) => format!("{} {}", date.day, &game_model::calendar::MONTH_NAMES[usize::from(date.month - 1)][..3]),
        None => DASH.to_owned(),
    }
}

fn rows_note(held: &Held) -> Option<String> {
    match &held.rows {
        super::battle::RowsState::Failed(why) => Some(format!("{} {why}", super::battle::ROWS_UNREAD)),
        _ => None,
    }
}

fn reinforcements(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, start: i32) {
    if !pen.fold(Section::Reinforcements, REINFORCEMENTS, None, None, held.is_open(Section::Reinforcements)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), false) };
    let committed = [0, 1].map(|side| rows.land.committed_ever(hour, side).map_or_else(|| DASH.to_owned(), |n| whole(n as i64)));
    pen.row(Key::of("battle row committed"), DIVISIONS_COMMITTED, committed);
    let reserve = [0, 1].map(|side| rows.land.most_in_reserve(hour, side).map_or_else(|| DASH.to_owned(), |(n, _)| whole(n as i64)));
    pen.row(Key::of("battle row reserve"), MOST_IN_RESERVE, reserve);
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let line = pen.c.battle_row_height;
    let label_w = pen.c.battle_row_label_width / 2.0;
    for side in 0..2 {
        let top = pen.y;
        pen.put(Key::of(("battle arrival label", side as u8)), [ATTACKER, DEFENDER][side], TypeRole::Label, ColourRole::TextSecondary, pen.x0, top, line, 0.0, Some(label_w));
        let track = Rect::new(pen.x0 + label_w, top + line * 0.2, pen.x1, top + line * 0.85);
        if pen.visible(track.y0, track.y1) {
            let hair = pen.ink(ColourRole::Hairline);
            pen.b.rect(Key::of(("battle arrival base", side as u8)), Rect::new(track.x0, track.y1 - pen.c.control_stroke, track.x1, track.y1), &RectStyle::fill(hair));
            let colour = pen.sides[side];
            let arrivals = rows.land.arrivals(hour, side);
            let most = arrivals.iter().map(|arrival| arrival.divisions).max().unwrap_or(1).max(1);
            for (at, arrival) in arrivals.iter().enumerate() {
                let span = f64::from((end - start).max(1));
                let x = track.x0 + (f64::from(arrival.hour - start) / span).clamp(0.0, 1.0) as f32 * track.width();
                let h = track.height() * (0.35 + 0.65 * arrival.divisions as f32 / most as f32);
                let w = pen.c.control_stroke * 3.0;
                pen.b.rect(Key::of(("battle arrival", side as u8, at as u32)), Rect::new(x - w / 2.0, track.y1 - h, x + w / 2.0, track.y1), &RectStyle::fill(colour).radius(w / 3.0));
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
            pen.note(Key::of(("battle tactic none", side as u8)), DASH);
        }
        let shown = pen.shown_rows(Section::Tactics, side as u8, TACTIC_ROWS);
        for (at, share) in shares.iter().take(shown).enumerate() {
            let top = pen.y;
            let part = share.hours as f32 / total.max(1) as f32;
            let k = Key::of(("battle tactic", side as u8, at));
            let pct = format!("{}%", (part * 100.0).round() as i64);
            let bar_w = pen.c.battle_axis_width * 1.5;
            pen.put(k.child("pct"), &pct, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x1, top, line, 1.0, None);
            let bar = Rect::new(pen.x1 - pen.c.battle_axis_width - bar_w, top + (line - pen.c.battle_bar_height) / 2.0, pen.x1 - pen.c.battle_axis_width, top + (line + pen.c.battle_bar_height) / 2.0);
            pen.bar(k.child("bar"), bar, part, pen.sides[side], false);
            let name = rows.tactic_name(&share.tactic).to_owned();
            pen.put(k.child("name"), &name, TypeRole::Body, ColourRole::TextPrimary, pen.x0, top, line, 0.0, Some((bar.x0 - pen.x0 - pen.c.battle_dot_size).max(0.0)));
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
            RectStyle::paint(scene_marks::Paint::Ramp { ramp: id, t: (f32::from(per_mille) / 1000.0).into(), alpha: 1.0 })
        }
    }
}

fn weather(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32) {
    let days = rows.map(|rows| rows.weather.days(hour)).unwrap_or_default();
    let count = (!days.is_empty()).then(|| format!("{} {DAYS}", whole(days.len() as i64)));
    if !pen.fold(Section::Weather, WEATHER, count, None, held.is_open(Section::Weather)) {
        return;
    }
    if rows.is_none() {
        return waiting(pen, rows_note(held).as_deref(), false);
    }
    let codes = native_world::weather::CODES;
    let gap = pen.c.battle_tile_gap;
    let tile_h = pen.c.battle_tile_height;
    let per_row = days.len().clamp(1, 24);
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
                Ok(code) => codes.iter().find(|known| known.value == *code).map_or(DASH, |known| known.label).to_owned(),
                Err(why) => why.clone(),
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
        let w = pen.shape(&label, TypeRole::Body, None).width + pen.c.battle_mark_size + pen.c.battle_dot_size * 3.0;
        if x + w > pen.x1 {
            x = pen.x0;
            pen.y += line;
        }
        let mark = pen.c.battle_mark_size;
        let top = pen.y;
        if pen.visible(top, top + line) {
            let style = swatch(pen.tokens, code.swatch).radius(mark / 4.0);
            pen.b.rect(Key::of(("battle weather key", at as u8)), Rect::new(x, top + (line - mark) / 2.0, x + mark, top + (line + mark) / 2.0), &style);
        }
        pen.put(Key::of(("battle weather label", at as u8)), &label, TypeRole::Body, ColourRole::TextSecondary, x + mark + pen.c.battle_dot_size, top, line, 0.0, None);
        x += w;
    }
    if missing > 0 {
        let label = format!("{} {}", crate::missing::NOT_RECORDED, missing);
        pen.put(Key::of("battle weather missing"), &label, TypeRole::Body, ColourRole::TextTertiary, x, pen.y, line, 0.0, None);
    }
    pen.y += line;
    pen.node(Key::of("battle weather"), egui::accesskit::Role::Group, WEATHER, Some(codes.iter().enumerate().filter(|(at, _)| counts[*at] > 0).map(|(at, code)| format!("{} {}", code.label, counts[at])).collect::<Vec<_>>().join(", ")), Rect::new(pen.x0, top, pen.x1, pen.y));
    pen.gap();
}

fn day_label(day: i32) -> String {
    widget_data::date::format_day(battle_weather::first_hour_of(day))
}

fn naval(pen: &mut Pen<'_, '_>, input: &Input<'_>) {
    let held = input.held;
    let detail = match &held.naval_detail {
        DetailState::Ready(detail) => detail,
        DetailState::Wanted | DetailState::Loading => return waiting(pen, None, false),
        DetailState::Missing(_) => return waiting(pen, Some(crate::missing::NOT_RECORDED), false),
        DetailState::Failed(why) => return waiting(pen, Some(&format!("{} {why}", super::naval_battle::DETAIL_UNREAD)), true),
    };
    let hour = input.hour;
    let span = held.clock.as_ref().map(super::battle::Local::span);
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
    let plot = Plot { start: detail.start_hour, end, max, min: 0.0, percent: false };
    let area = chart_frame(pen, Section::Ships as u8, &plot);
    draw_lines(pen, Section::Ships as u8, area, &plot, &all);
    playhead(pen, Section::Ships as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Ships as u8, area, &plot, at);
        let lines = (0..2).map(|side| Line::Pair([ATTACKER, DEFENDER][side].to_owned(), at_hour(&all[side].points, at).map_or_else(|| DASH.to_owned(), |v| whole(v.round() as i64)))).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen)], hour_of(at)), subtitle: None, lines });
    }
    pen.gap();
}

fn lane_icon(lane: usize, c: &ChromeStyle) -> Option<Icon> {
    match lane {
        0..=2 => Some(Icon { handle: Arc::from(dataset::art::sprite_frame(STAT_SPRITE, STAT_FRAMES[lane], "").handle.as_ref()), width: c.battle_lane_icon_size, height: c.battle_lane_icon_size, tinted: false }),
        3 => Some(Icon { handle: Arc::from(dataset::art::sprite_frame(STAT_SPRITE, STAT_FRAMES[3], "").handle.as_ref()), width: c.battle_lane_icon_size, height: c.battle_lane_icon_size, tinted: false }),
        4 => Some(Icon { handle: Arc::from(dataset::art::sprite(BOMBER_SPRITE, "").handle.as_ref()), width: c.battle_lane_wide_width, height: c.battle_lane_icon_size, tinted: false }),
        _ => None,
    }
}

fn lane_name(rows: &BattleRows, lane: usize) -> String {
    rows.lane_names.get(lane).cloned().flatten().map_or_else(|| native_naval::battle_ships::LANE_KEYS.get(lane).map_or_else(|| DASH.to_owned(), |key| (*key).to_owned()), |name| title_words(&name))
}

fn damage_chart(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, names: &Names, hour: i32, start: i32) {
    let side_name = |side: usize| names.lead[side].as_ref().map_or_else(|| [ATTACKER, DEFENDER][side].to_owned(), |country| country.name.clone());
    let labels = vec![format!("{DAMAGE_TO} {}", side_name(0)), format!("{DAMAGE_TO} {}", side_name(1))];
    let chosen = held.chosen(Section::Damage).min(1);
    if !pen.fold(Section::Damage, DAMAGE_TO, None, Some((&labels, chosen)), held.is_open(Section::Damage)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), matches!(held.rows, super::battle::RowsState::Failed(_))) };
    let side = usize::from(chosen);
    let hours: Vec<(i32, [i64; LANES])> = rows.naval.upto(hour).iter().filter_map(|held| held.sides.as_ref().ok().map(|sides| (held.hour, sides[side].received))).collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let max = nice(hours.iter().map(|(_, lanes)| lanes.iter().sum::<i64>() as f64 / 100_000.0).fold(0.0, f64::max));
    let plot = Plot { start, end, max, min: 0.0, percent: false };
    let area = chart_frame(pen, Section::Damage as u8, &plot);
    let colours: Vec<Color> = LANE_SERIES.iter().map(|&slot| series(pen.tokens, slot).with_alpha(pen.stack_opacity)).collect();
    let edge = pen.ink(ColourRole::GlassPanelFlat);
    if pen.visible(area.y0, area.y1) {
        for (at, window) in hours.windows(2).enumerate() {
            let ((h0, lanes), (h1, _)) = (window[0], window[1]);
            let (x0, x1) = (x_of(area, &plot, f64::from(h0)), x_of(area, &plot, f64::from(h1)));
            let mut base = 0.0;
            for lane in 0..5 {
                let value = lanes[lane] as f64 / 100_000.0;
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
        let lines = (0..5).filter(|&lane| lanes[lane] > 0).map(|lane| Line::Bar { label: lane_name(rows, lane), value: tenths(lanes[lane]), share: 0.0, colour: series(pen.tokens, LANE_SERIES[lane]), icon: lane_icon(lane, pen.c) }).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[side], hour_of(at)), subtitle: None, lines });
    }
    let line = pen.c.battle_row_height;
    let mut x = pen.x0;
    let half = pen.width() / 2.0;
    for (n, lane) in (0..5).filter(|&lane| totals[lane] > 0).enumerate() {
        if n > 0 && n % 2 == 0 {
            pen.y += line;
            x = pen.x0;
        }
        let top = pen.y;
        let mark = pen.c.battle_mark_size;
        if pen.visible(top, top + line) {
            let colour = series(pen.tokens, LANE_SERIES[lane]);
            pen.b.rect(Key::of(("battle damage key", lane as u8)), Rect::new(x, top + (line - mark) / 2.0, x + mark, top + (line + mark) / 2.0), &RectStyle::fill(colour).radius(mark / 4.0));
        }
        let mut lx = x + mark + pen.c.battle_dot_size;
        if let Some(icon) = lane_icon(lane, pen.c) {
            pen.icon(Key::of(("battle damage icon", lane as u8)), &icon, lx, top, line);
            lx += icon.width + pen.c.battle_dot_size / 2.0;
        }
        let name = lane_name(rows, lane);
        let w = pen.put(Key::of(("battle damage name", lane as u8)), &name, TypeRole::Body, ColourRole::TextSecondary, lx, top, line, 0.0, None);
        pen.put(Key::of(("battle damage total", lane as u8)), &whole((totals[lane] + 50_000) / 100_000), TypeRole::DataStrong, ColourRole::TextPrimary, lx + w + pen.c.battle_dot_size / 2.0, top, line, 0.0, None);
        x += half;
    }
    pen.y += line;
    pen.gap();
}

fn sources(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32) {
    if !pen.fold(Section::Sources, DAMAGE_BY_SOURCE, None, None, held.is_open(Section::Sources)) {
        return;
    }
    let Some(rows) = rows else { return waiting(pen, rows_note(held).as_deref(), false) };
    let latest = rows.naval.upto(hour).iter().rev().find_map(|held| held.sides.as_ref().ok().copied());
    let Some(sides) = latest else {
        return pen.note(Key::of("battle sources none"), DASH);
    };
    let most = (0..5).flat_map(|lane| [sides[0].received[lane], sides[1].received[lane]]).max().unwrap_or(1).max(1);
    let line = pen.c.battle_row_height;
    let label_w = pen.c.battle_row_label_width + pen.c.battle_lane_wide_width;
    let value_w = pen.c.battle_axis_width * 1.4;
    for lane in (0..5).filter(|&lane| sides[0].received[lane] > 0 || sides[1].received[lane] > 0) {
        let top = pen.y;
        let mid = (pen.x0 + pen.x1) / 2.0;
        let k = Key::of(("battle source", lane as u8));
        let colour = series(pen.tokens, LANE_SERIES[lane]);
        let a = tenths(sides[0].received[lane]);
        let b = tenths(sides[1].received[lane]);
        pen.put(k.child("a"), &a, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x0, top, line, 0.0, Some(value_w));
        pen.put(k.child("b"), &b, TypeRole::FigureStrong, ColourRole::TextPrimary, pen.x1, top, line, 1.0, Some(value_w));
        let bar_h = pen.c.battle_bar_height;
        let left = Rect::new(pen.x0 + value_w, top + (line - bar_h) / 2.0, mid - label_w / 2.0, top + (line + bar_h) / 2.0);
        let right = Rect::new(mid + label_w / 2.0, left.y0, pen.x1 - value_w, left.y1);
        pen.bar(k.child("bar a"), left, sides[0].received[lane] as f32 / most as f32, colour, true);
        pen.bar(k.child("bar b"), right, sides[1].received[lane] as f32 / most as f32, colour, false);
        let name = lane_name(rows, lane);
        let icon = lane_icon(lane, pen.c);
        let name_w = pen.shape(&name, TypeRole::Body, None).width + icon.as_ref().map_or(0.0, |icon| icon.width + pen.c.battle_dot_size / 2.0);
        let mut x = mid - name_w / 2.0;
        if let Some(icon) = icon {
            pen.icon(k.child("icon"), &icon, x, top, line);
            x += icon.width + pen.c.battle_dot_size / 2.0;
        }
        pen.put(k.child("name"), &name, TypeRole::Body, ColourRole::TextSecondary, x, top, line, 0.0, None);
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
    ship.name.clone().unwrap_or_else(|| if ship.convoy { CONVOY.to_owned() } else { DASH.to_owned() })
}

fn ship_list(pen: &mut Pen<'_, '_>, held: &Held, rows: Option<&BattleRows>, hour: i32, section: Section) {
    let sunk = section == Section::Sunk;
    let lists: Option<[Vec<&Ship>; 2]> = rows.map(|rows| [0u8, 1].map(|side| if sunk { rows.naval.sunk(hour, side) } else { rows.naval.damaged(side) }));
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
                let by = ship.sunk_by.clone().unwrap_or_else(|| DASH.to_owned());
                format!("{} · {by}", ship.sunk.map_or_else(|| DASH.to_owned(), short_hour))
            } else {
                ship.class.clone().unwrap_or_else(|| DASH.to_owned())
            };
            let right_w = pen.c.battle_axis_width * 1.8;
            pen.put(k.child("name"), &name, TypeRole::DataStrong, ColourRole::TextPrimary, x, top + line * 0.08, line * 0.46, 0.0, Some((pen.x1 - right_w - x).max(0.0)));
            pen.put(k.child("sub"), &sub, TypeRole::Label, ColourRole::TextSecondary, x, top + line * 0.5, line * 0.42, 0.0, Some((pen.x1 - right_w - x).max(0.0)));
            if sunk {
                mix_bar(pen, k.child("mix"), ship, Rect::new(pen.x1 - right_w + pen.c.battle_dot_size, top + (line - pen.c.battle_bar_height) / 2.0, pen.x1, top + (line + pen.c.battle_bar_height) / 2.0));
            } else {
                let hp = format!("{} / {}", fixed5(ship.hit_points), fixed5(ship.maximum));
                pen.put(k.child("hp"), &hp, TypeRole::LabelStrong, ColourRole::TextPrimary, pen.x1, top + line * 0.08, line * 0.46, 1.0, None);
                let bar = Rect::new(pen.x1 - right_w + pen.c.battle_dot_size, top + line * 0.62, pen.x1, top + line * 0.62 + pen.c.battle_bar_height - 1.0);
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

fn short_hour(hour: i32) -> String {
    match game_model::calendar::game_date(hour) {
        Some(date) => format!("{} · {:02}:00", short_day(hour), date.hour % 24),
        None => DASH.to_owned(),
    }
}

fn mix_bar(pen: &mut Pen<'_, '_>, key: Key, ship: &Ship, rect: Rect) {
    if !pen.visible(rect.y0, rect.y1) {
        return;
    }
    let total = ship.damage_taken().max(1);
    let track = pen.ink(ColourRole::FillControl);
    pen.b.rect(key.child("track"), rect, &RectStyle::fill(track).radius(rect.height() / 2.0));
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
    let subtitle = format!("{role} · {}", ship.class.clone().unwrap_or_else(|| DASH.to_owned()));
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
            let name = source.map_or_else(|| DASH.to_owned(), ship_name);
            let colour = source.map_or(pen.sides[1 - side], |source| pen.sides[usize::from(source.side.min(1))]);
            lines.push(Line::Bar { label: name, value: tenths(entry.damage), share: entry.damage as f32 / most as f32, colour, icon: source.and_then(|source| hull(source, pen.c, false)) });
        }
    }
    if let Some(by) = &ship.sunk_by {
        lines.push(Line::Rule);
        lines.push(Line::Pair(SUNK_BY.to_owned(), ship.sunk.map_or_else(|| DASH.to_owned(), short_hour)));
        lines.push(Line::Pair(by.clone(), String::new()));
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
            points: hours.iter().filter(|held| held.sides.as_ref().is_ok_and(|sides| sides[0].ships + sides[1].ships > 0)).map(|held| (held.hour, held.sides.as_ref().ok().and_then(|sides| if chosen == 0 { sides[side].organisation_share() } else { sides[side].strength() }).map(|share| share as f64 / 1_000.0))).collect(),
        })
        .collect();
    let end = held.clock.as_ref().map_or(hour, |clock| clock.span().last).max(start + 1);
    let plot = Plot { start, end, max: 100.0, min: 0.0, percent: true };
    let area = chart_frame(pen, Section::Fleet as u8, &plot);
    draw_lines(pen, Section::Fleet as u8, area, &plot, &all);
    playhead(pen, Section::Fleet as u8, area, &plot, hour);
    if let Some(at) = hover_hour(pen, area, &plot, hour) {
        hover_line(pen, Section::Fleet as u8, area, &plot, at);
        let lines = (0..2).map(|side| Line::Pair([ATTACKER, DEFENDER][side].to_owned(), at_hour(&all[side].points, at).map_or_else(|| DASH.to_owned(), |v| format!("{}%", v.round() as i64)))).collect();
        let x = x_of(area, &plot, f64::from(at));
        pen.card = Some(Card { anchor: Rect::new(x, area.y0, x + 1.0, area.y1), icon: None, title: format!("{} · {}", labels[usize::from(chosen)], hour_of(at)), subtitle: None, lines });
    }
    let fought: Vec<_> = hours.iter().filter_map(|held| held.sides.as_ref().ok()).filter(|sides| sides[0].ships + sides[1].ships > 0).collect();
    let (first, last) = (fought.first(), fought.last());
    let span = |share: fn(&native_naval::battle_ships::FleetSide) -> Option<i64>, side: usize| match (first.and_then(|s| share(&s[side])), last.and_then(|s| share(&s[side]))) {
        (Some(a), Some(b)) => format!("{} \u{2192} {}", percent(a), percent(b)),
        _ => DASH.to_owned(),
    };
    pen.row(Key::of("battle row fleet org"), ORGANISATION, [span(|s| s.organisation_share(), 0), span(|s| s.organisation_share(), 1)]);
    pen.row(Key::of("battle row fleet str"), STRENGTH, [span(|s| s.strength(), 0), span(|s| s.strength(), 1)]);
    let hp = |side: usize| last.map_or_else(|| DASH.to_owned(), |s| format!("{} / {}", fixed5(s[side].hit_points), fixed5(s[side].maximum)));
    pen.row(Key::of("battle row fleet hp"), HIT_POINTS, [hp(0), hp(1)]);
    pen.gap();
}

fn draw_card(pen: &mut Pen<'_, '_>, card: &Card, pane: Rect) {
    let c = pen.c;
    let width = c.battle_card_width.min(pane.width() - c.battle_dot_size * 2.0);
    let pad = c.battle_card_pad;
    let line = c.battle_row_height;
    let head = if card.icon.is_some() { c.battle_hull_large_height.max(line * 2.0) } else if card.subtitle.is_some() { line * 2.0 } else { line };
    let body: f32 = card.lines.iter().map(|l| match l {
        Line::Rule => c.battle_dot_size,
        Line::Bar { .. } => line + c.battle_bar_height,
        _ => line,
    }).sum();
    let height = pad * 2.0 + head + c.battle_dot_size + body;
    let room_above = card.anchor.y0 - pane.y0;
    let y = if room_above >= height + c.battle_dot_size { card.anchor.y0 - height - c.battle_dot_size } else { (card.anchor.y1 + c.battle_dot_size).min(pane.y1 - height).max(pane.y0) };
    let px = pen.pointer.map_or(card.anchor.x0, |[x, _]| x);
    let x = (px - width / 2.0).clamp(pane.x0 + c.battle_dot_size, (pane.x1 - width - c.battle_dot_size).max(pane.x0));
    let plate = Rect::new(x, y, x + width, y + height);
    let radius = pen.tokens.radius.get(c.overlay_radius);
    let (fill, edge) = (pen.ink(c.overlay_plate), pen.ink(c.overlay_edge));
    pen.b.rect(Key::of("battle card plate"), plate, &RectStyle::fill(fill).radius(radius).stroke(c.control_stroke, edge));
    let saved = (pen.x0, pen.x1, pen.view);
    pen.x0 = plate.x0 + pad;
    pen.x1 = plate.x1 - pad;
    pen.view = plate;
    let mut top = plate.y0 + pad;
    let mut tx = pen.x0;
    if let Some(icon) = &card.icon {
        pen.icon(Key::of("battle card icon"), icon, tx, top, head);
        tx += icon.width + c.battle_dot_size * 1.5;
    }
    let title_h = if card.subtitle.is_some() { head / 2.0 } else { head };
    pen.put(Key::of("battle card title"), &card.title, TypeRole::BodyStrong, c.overlay_ink, tx, top, title_h, 0.0, Some((pen.x1 - tx).max(0.0)));
    if let Some((subtitle, colour)) = &card.subtitle {
        let mark = c.battle_mark_size;
        let sy = top + title_h;
        pen.b.rect(Key::of("battle card mark"), Rect::new(tx, sy + (title_h - mark) / 2.0, tx + mark, sy + (title_h + mark) / 2.0), &RectStyle::fill(*colour).radius(mark / 4.0));
        pen.put(Key::of("battle card subtitle"), subtitle, TypeRole::Label, c.overlay_quiet_ink, tx + mark + c.battle_dot_size, sy, title_h, 0.0, Some((pen.x1 - tx - mark).max(0.0)));
    }
    top += head + c.battle_dot_size;
    for (at, l) in card.lines.iter().enumerate() {
        let k = Key::of(("battle card line", at as u16));
        match l {
            Line::Rule => {
                let colour = pen.ink(c.overlay_line);
                pen.b.rect(k, Rect::new(pen.x0, top + c.battle_dot_size / 2.0, pen.x1, top + c.battle_dot_size / 2.0 + c.control_stroke), &RectStyle::fill(colour));
                top += c.battle_dot_size;
            }
            Line::Heading(text) => {
                pen.put(k, text, TypeRole::Label, c.overlay_quiet_ink, pen.x0, top, line, 0.0, None);
                top += line;
            }
            Line::Pair(label, value) => {
                let negative = value == SUNK;
                pen.put(k.child("v"), value, TypeRole::DataStrong, if negative { c.negative_ink } else { c.overlay_ink }, pen.x1, top, line, 1.0, None);
                let room = pen.width() - pen.shape(value, TypeRole::DataStrong, None).width - c.battle_dot_size;
                pen.put(k.child("l"), label, TypeRole::Body, c.overlay_quiet_ink, pen.x0, top, line, 0.0, Some(room.max(0.0)));
                top += line;
            }
            Line::Bar { label, value, share, colour, icon } => {
                let mut lx = pen.x0;
                if let Some(icon) = icon {
                    pen.icon(k.child("icon"), icon, lx, top, line);
                    lx += icon.width + c.battle_dot_size / 2.0;
                }
                pen.put(k.child("v"), value, TypeRole::DataStrong, c.overlay_ink, pen.x1, top, line, 1.0, None);
                pen.put(k.child("l"), label, TypeRole::Body, c.overlay_quiet_ink, lx, top, line, 0.0, Some((pen.width() * 0.55).max(0.0)));
                top += line;
                if *share > 0.0 {
                    let bar = Rect::new(pen.x0, top, pen.x1, top + c.battle_bar_height - 1.0);
                    pen.bar(k.child("bar"), bar, *share, *colour, false);
                }
                top += c.battle_bar_height;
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
        self.battle_dot_size / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::title_words;

    #[test]
    fn a_damage_lane_takes_the_game_label_without_its_value_placeholders() {
        assert_eq!(title_words("  By light guns: $NUM|.0H$ ($RATIO|%.0H$)\n"), "Light Guns");
        assert_eq!(title_words("By depth charges:  ()"), "Depth Charges", "placeholders the reader already dropped leave no colon or brackets");
        assert_eq!(title_words("Torpedoes"), "Torpedoes");
    }
}
