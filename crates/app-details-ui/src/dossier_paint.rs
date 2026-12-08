use std::sync::Arc;

use app_details::details::leaders::{
    self, BATTLES, CLOSE_NAME, COLUMNS, COMMAND, COMMANDER, COMMANDING_SINCE, COUNTRY, EARLIER_COMMAND, EXPERIENCE, Fold, Hit, IN_SERVICE, LIVE, LOST, Laid, Menu,
    NEXT_NAME, NO_COMMAND, NO_TRAINING, NO_TRAITS, ONE, PIN_DATE, PIN_NAME, PINNED_AT, PORTRAIT, PREV_NAME, Paint, RANK, READING_DOSSIER, SERVICE, SETTINGS_NAME,
    SKILL, STATUS, TIME_NAME, TRAIT_EXPERIENCE, TRAITS, TRY_AGAIN, TWO, WON, assignment_dates, career_of, contains, experience_figure, format_int, key,
    service_start, spoken_experience, text_shown, whole_of, window_title,
};
use app_details::missing::{BUSY, NOT_RECORDED};
use app_state::details::Read;
use app_state::settings::DossierColumns;
use native_land::detail::leaders::{CommanderDossier, TrainingRead, TraitsRead};
use scene_marks::{ClipId, Color, Key, Point, Rect, RectStyle, SceneBuilder, TextMeasure};
use scene_style::{ColourRole, FamilyStyles, SpaceRole, Tokens, TypeRole};
use widget_core::icons::{self, Icon};
use widget_data::art::ArtAtlas;
use widget_data::ctx::baseline;
use widget_data::date::{format_date_time, format_day};

use crate::parts::{Kit, Pointer, half, twice};
use crate::plate::plate;

const SKILL_SPRITE: &str = "GFX_trait_";
const SKILL_BADGE: &str = "GFX_land_battle_leader_skill_bg";

struct Pen<'a> {
    b: SceneBuilder,
    hits: Vec<(Rect, Hit)>,
    nodes: Vec<app_base::access::Node>,
    states: Vec<app_base::access::Control>,
    kit: Kit<'a>,
    wants: Vec<(Arc<str>, scene_marks::ArtSize)>,
    tokens: &'a Tokens,
    text: &'a dyn TextMeasure,
    art: &'a dyn ArtAtlas,
}

impl Pen<'_> {
    fn ink(&self, role: ColourRole) -> Color {
        self.tokens.colour(role).into()
    }

    fn shape(&self, s: &str, role: TypeRole, room: Option<f32>) -> scene_marks::ShapedText {
        self.text.shape(s, &self.tokens.type_scale.get(role), room)
    }

    fn line(&mut self, k: Key, s: &str, role: TypeRole, ink: ColourRole, x: f32, y: f32, h: f32, room: Option<f32>) -> f32 {
        let shaped = self.shape(s, role, room);
        let colour = self.ink(ink);
        self.b.text(k, Point::new(x, baseline(y, h, &shaped)), &shaped, colour);
        shaped.width
    }

    fn right(&mut self, k: Key, s: &str, role: TypeRole, ink: ColourRole, x1: f32, y: f32, h: f32) -> f32 {
        let shaped = self.shape(s, role, None);
        let colour = self.ink(ink);
        self.b.text(k, Point::new(x1 - shaped.width, baseline(y, h, &shaped)), &shaped, colour);
        shaped.width
    }

    fn rule(&mut self, k: Key, x0: f32, x1: f32, y: f32) {
        let hair = self.tokens.space.get(SpaceRole::Hair);
        let colour = self.ink(ColourRole::Hairline);
        self.b.rect(k, Rect::new(x0, y, x1, y + hair), &RectStyle::fill(colour));
    }

    fn picture(&mut self, k: Key, rect: Rect, art: Option<&widget_data::art::Art>, fallback: &str) {
        let radius = self.tokens.space.get(SpaceRole::Hair);
        let look = widget_core::flag::Look { tokens: self.tokens, styles: self.kit.styles, atlas: self.art };
        self.wants.extend(app_details::details::controls::picture(&mut self.b, &look, k, rect, art, fallback, radius));
    }

    fn bar(&mut self, k: Key, rect: Rect, share: Option<f64>) {
        let radius = half(rect.height());
        let track = self.ink(ColourRole::BarTrack);
        self.b.rect(k.child("track"), rect, &RectStyle::fill(track).radius(radius));
        if let Some(share) = share {
            let w = (rect.width() * share as f32).clamp(0.0, rect.width());
            if w > 0.0 {
                let fill = self.ink(ColourRole::Accent);
                self.b.rect(k.child("fill"), Rect::new(rect.x0, rect.y0, rect.x0 + w, rect.y1), &RectStyle::fill(fill).radius(radius));
            }
        }
    }

    fn node(&mut self, k: Key, role: egui::accesskit::Role, actionable: bool, name: &str, value: Option<String>, bounds: Rect) {
        self.nodes.push(app_base::access::Node { key: k, parent: None, role, actionable, name: name.to_owned(), value, bounds });
    }
}

struct Frame {
    focus: Option<Hit>,
    keys: bool,
    pointer: Option<app_details::details::battle_pane::Spot>,
}

impl Frame {
    fn hovered(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|p| contains(rect, p))
    }

    fn ring(&self, hit: Hit) -> bool {
        self.keys && self.focus == Some(hit)
    }
}

#[expect(clippy::too_many_arguments, reason = "draws one header icon button through the kit from its hit, place, glyph and state")]
fn icon_button(pen: &mut Pen<'_>, frame: &Frame, hit: Hit, rect: Rect, icon: Icon, name: &str, on: bool, enabled: bool) -> app_base::access::Node {
    let kit = pen.kit;
    kit.icon_button(&mut pen.b, key(hit), rect, icon, name, enabled, frame.ring(hit), Pointer { hovered: frame.hovered(rect), pressed: on })
}

fn focus_ring(pen: &mut Pen<'_>, frame: &Frame, hit: Hit, rect: Rect) {
    if frame.ring(hit) {
        let kit = pen.kit;
        kit.ring(&mut pen.b, key(hit), rect);
    }
}


struct Header {
    height: f32,
}

fn header(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &leaders::Held, read: Option<&Read<CommanderDossier>>, pin_refused: Option<&str>, w: f32) -> Header {
    let f = &styles.frame;
    let c = &styles.chrome;
    let height = f.header_height;
    let control = f.control_height;
    let cy = half(height - control);
    pen.rule(Key::of("leader dossier header rule"), 0.0, w, height - pen.tokens.space.get(SpaceRole::Hair));
    pen.hits.push((Rect::new(0.0, 0.0, w, height), Hit::Title));
    let mut right = w - f.header_pad_right;
    let place = |right: &mut f32| {
        let rect = Rect::new(*right - control, cy, *right, cy + control);
        *right = rect.x0 - f.control_gap;
        rect
    };
    let close = place(&mut right);
    let node = icon_button(pen, frame, Hit::Close, close, Icon::Close, CLOSE_NAME, false, true);
    pen.nodes.push(node);
    pen.hits.push((close, Hit::Close));
    let gear = place(&mut right);
    let node = icon_button(pen, frame, Hit::Gear, gear, Icon::Settings, SETTINGS_NAME, held.menu == Some(Menu::Gear), true);
    pen.nodes.push(node);
    pen.states.push(app_base::access::Control::pressed(key(Hit::Gear), held.menu == Some(Menu::Gear)));
    pen.hits.push((gear, Hit::Gear));
    let pin = place(&mut right);
    let pin_name = pin_refused.map_or_else(|| PIN_NAME.to_owned(), |why| format!("Can’t pin: {why}"));
    let mut node = icon_button(pen, frame, Hit::Pin, pin, Icon::Plus, &pin_name, false, pin_refused.is_none());
    node.value = pin_refused.map(str::to_owned);
    pen.nodes.push(node);
    pen.hits.push((pin, Hit::Pin));
    right -= f.title_gap;

    let chip_label = if held.following { LIVE.to_owned() } else { format_day(held.hour) };
    let shaped = pen.shape(&chip_label, TypeRole::Ui, None);
    let dot = f.live_dot_size;
    let chevron = f.chevron_size;
    let chip_w = c.tab_pad_x + dot + c.tab_gap + shaped.width + c.tab_gap + chevron + c.tab_pad_x;
    let chip = Rect::new(right - chip_w, cy, right, cy + control);
    let open = held.menu == Some(Menu::Time);
    let kit = pen.kit;
    kit.chip(&mut pen.b, key(Hit::Time), chip, Pointer { hovered: frame.hovered(chip), pressed: open }, frame.ring(Hit::Time));
    let dx = chip.x0 + c.tab_pad_x;
    let dot_rect = Rect::new(dx, chip.y0 + half(control - dot), dx + dot, chip.y0 + half(control + dot));
    let accent = pen.ink(ColourRole::Accent);
    if held.following {
        pen.b.rect(key(Hit::Time).child("dot"), dot_rect, &RectStyle::fill(accent).radius(half(dot)));
    } else {
        pen.b.rect(key(Hit::Time).child("dot"), dot_rect, &RectStyle::fill(Color::TRANSPARENT).radius(half(dot)).stroke(c.control_stroke, accent));
    }
    let primary = pen.ink(ColourRole::TextPrimary);
    pen.b.text(key(Hit::Time), Point::new(dot_rect.x1 + c.tab_gap, baseline(chip.y0, control, &shaped)), &shaped, primary);
    let cx = chip.x1 - c.tab_pad_x - chevron;
    let tertiary = pen.ink(ColourRole::TextTertiary);
    icons::draw_marks(&mut pen.b, key(Hit::Time).child("chevron"), Rect::new(cx, chip.y0 + half(control - chevron), cx + chevron, chip.y0 + half(control + chevron)), Icon::ChevronDown, tertiary);
    pen.hits.push((chip, Hit::Time));
    pen.node(key(Hit::Time), egui::accesskit::Role::ComboBox, true, TIME_NAME, Some(chip_label), chip);
    right = chip.x0 - f.title_gap;

    if matches!(read, Some(Read::Ready(d)) if d.choices.len() > 1) {
        let next = place(&mut right);
        let prev = place(&mut right);
        let node = icon_button(pen, frame, Hit::Prev, prev, Icon::ChevronLeft, PREV_NAME, false, true);
        pen.nodes.push(node);
        let node = icon_button(pen, frame, Hit::Next, next, Icon::ChevronRight, NEXT_NAME, false, true);
        pen.nodes.push(node);
        pen.hits.push((prev, Hit::Prev));
        pen.hits.push((next, Hit::Next));
        right = prev.x0 - f.title_gap;
    }

    let glyph = f.icon_size;
    let mut x = f.header_pad_left;
    let secondary = pen.ink(ColourRole::TextSecondary);
    icons::draw_marks(&mut pen.b, Key::of("leader dossier header icon"), Rect::new(x, half(height - glyph), x + glyph, half(height + glyph)), Icon::Medal, secondary);
    x += glyph + f.title_gap;
    let title = window_title(read);
    let career = career_of(read);
    let room = (right - x).max(0.0);
    let used = pen.line(key(Hit::Title), &title, f.title_font, ColourRole::TextPrimary, x, 0.0, height, Some(room));
    if title != career {
        let after = x + used + f.title_gap;
        pen.line(Key::of("leader dossier career"), career, f.summary_font, f.summary_ink, after, 0.0, height, Some((right - after).max(0.0)));
    }
    pen.node(key(Hit::Title), egui::accesskit::Role::Label, false, &title, Some(format_date_time(held.hour)), Rect::new(0.0, 0.0, right, height));
    Header { height }
}

#[expect(clippy::too_many_arguments, reason = "draws the open header menu over the window from its held state")]
fn menu(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &leaders::Held, columns: DossierColumns, career: &'static str, w: f32, top: f32) {
    let Some(which) = held.menu else { return };
    let c = &styles.chrome;
    let pad = c.widget_menu_pad;
    let row = c.widget_menu_row_height;
    let width = c.dossier_menu_width;
    let x1 = w - styles.frame.header_pad_right;
    let x0 = (x1 - width).max(0.0);
    let (heading, rows) = match which {
        Menu::Time => (TIME_NAME, [Hit::Live, Hit::PinDate].len() as f32),
        Menu::Gear => (career, 1.0),
    };
    let rect = Rect::new(x0, top, x1, top + twice(pad) + row * (rows + 1.0));
    plate(&mut pen.b, Key::of("leader dossier menu"), rect, pen.tokens, pen.tokens.radius.get(c.overlay_radius), true);
    pen.hits.push((rect, Hit::Body));
    let inner_x = x0 + pad + c.widget_menu_row_pad_x;
    let inner_x1 = x1 - pad - c.widget_menu_row_pad_x;
    let mut y = top + pad;
    pen.line(Key::of("leader dossier menu heading"), heading, c.group_font, c.group_ink, inner_x, y, row, Some(inner_x1 - inner_x));
    y += row;
    match which {
        Menu::Time => {
            for (hit, label, on) in [(Hit::Live, LIVE, held.following), (Hit::PinDate, PIN_DATE, !held.following)] {
                let r = Rect::new(x0 + pad, y, x1 - pad, y + row);
                let shown = if hit == Hit::PinDate && !held.following { format!("{PINNED_AT} {}", format_day(held.hour)) } else { label.to_owned() };
                let kit = pen.kit;
                let (mut node, state) = kit.row(&mut pen.b, key(hit), r, &shown, on, frame.hovered(r), frame.ring(hit));
                node.value = on.then(|| "selected".to_owned());
                pen.nodes.push(node);
                pen.states.push(state);
                pen.hits.push((r, hit));
                y += row;
            }
        }
        Menu::Gear => {
            pen.line(Key::of("leader dossier columns label"), COLUMNS, c.button_font, c.row_ink, inner_x, y, row, None);
            let labels = [(DossierColumns::One, ONE), (DossierColumns::Two, TWO)];
            let widths: Vec<f32> = labels.iter().map(|(_, label)| pen.shape(label, c.tab_font, None).width + twice(c.tab_pad_x)).collect();
            let total = widths.iter().sum::<f32>() + c.tab_gap + twice(c.tab_track_pad);
            let seg = row - twice(c.tab_track_pad);
            let track = Rect::new(inner_x1 - total, y, inner_x1, y + row);
            let kit = pen.kit;
            kit.track(&mut pen.b, Key::of("leader dossier columns track"), track);
            let mut x = track.x0 + c.tab_track_pad;
            for ((which, label), width) in labels.into_iter().zip(widths) {
                let r = Rect::new(x, track.y0 + c.tab_track_pad, x + width, track.y0 + c.tab_track_pad + seg);
                let hit = Hit::Columns(which);
                let on = columns == which;
                let (mut node, state) = kit.segment(&mut pen.b, key(hit), r, label, label, on, true, frame.hovered(r), frame.ring(hit));
                node.role = egui::accesskit::Role::RadioButton;
                node.value = on.then(|| "selected".to_owned());
                pen.nodes.push(node);
                pen.states.push(state);
                pen.hits.push((r, hit));
                x += width + c.tab_gap;
            }
        }
    }
}

struct Column {
    x0: f32,
    x1: f32,
    y: f32,
}

impl Column {
    fn w(&self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }
}

fn fold_head(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &leaders::Held, col: &mut Column, which: Fold, title: &str, count: Option<usize>) -> bool {
    let c = &styles.chrome;
    let h = c.dossier_fold_height;
    pen.rule(Key::of(("leader dossier fold rule", which as u8)), col.x0, col.x1, col.y);
    let rect = Rect::new(col.x0, col.y, col.x1, col.y + h);
    let hit = Hit::Fold(which);
    let open = !held.shut.contains(&which);
    if frame.hovered(rect) {
        let band = pen.ink(c.row_hover_band);
        pen.b.rect(key(hit).child("band"), rect, &RectStyle::fill(band).radius(pen.tokens.radius.get(c.control_radius)));
    }
    pen.line(key(hit), title, TypeRole::LabelStrong, ColourRole::TextPrimary, col.x0, col.y, h, Some(col.w()));
    let chevron = styles.frame.chevron_size;
    let cx = col.x1 - chevron;
    let tertiary = pen.ink(ColourRole::TextTertiary);
    icons::draw_marks(&mut pen.b, key(hit).child("chevron"), Rect::new(cx, col.y + half(h - chevron), col.x1, col.y + half(h + chevron)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, tertiary);
    if let Some(count) = count {
        pen.right(key(hit).child("count"), &format_int(count as i64), TypeRole::Label, ColourRole::TextTertiary, cx - styles.frame.title_gap, col.y, h);
    }
    focus_ring(pen, frame, hit, rect);
    pen.hits.push((rect, hit));
    pen.node(key(hit), egui::accesskit::Role::Button, true, title, Some(if open { "expanded" } else { "collapsed" }.to_owned()), rect);
    col.y += h;
    open
}

fn missing_line(pen: &mut Pen<'_>, styles: &FamilyStyles, col: &mut Column, k: Key, name: &str, why: &str) {
    app_details::missing::met(name, why, None);
    let h = styles.chrome.dossier_fact_height;
    pen.line(k, NOT_RECORDED, TypeRole::Label, ColourRole::TextTertiary, col.x0, col.y, h, Some(col.w()));
    pen.node(k, egui::accesskit::Role::ListItem, false, name, Some(NOT_RECORDED.to_owned()), Rect::new(col.x0, col.y, col.x1, col.y + h));
    col.y += h + styles.chrome.dossier_tile_row_gap;
}

fn traits(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &leaders::Held, dossier: &CommanderDossier, col: &mut Column) {
    let c = &styles.chrome;
    let count = match &dossier.traits {
        TraitsRead::Available(items) => Some(items.len()),
        TraitsRead::Missing(_) => None,
    };
    if !fold_head(pen, frame, styles, held, col, Fold::Traits, TRAITS, count) {
        return;
    }
    match &dossier.traits {
        TraitsRead::Missing(why) => missing_line(pen, styles, col, Key::of("leader dossier traits missing"), TRAITS, why.as_str()),
        TraitsRead::Available(items) if items.is_empty() => {
            let h = c.dossier_fact_height;
            pen.line(Key::of("leader dossier no traits"), NO_TRAITS, TypeRole::Label, ColourRole::TextSecondary, col.x0, col.y, h, None);
            pen.node(Key::of("leader dossier no traits"), egui::accesskit::Role::ListItem, false, TRAITS, Some(NO_TRAITS.to_owned()), Rect::new(col.x0, col.y, col.x1, col.y + h));
            col.y += h + c.dossier_tile_row_gap;
        }
        TraitsRead::Available(items) => {
            let gap = half(c.dossier_column_gap);
            let per_row = (((col.w() + gap) / (c.dossier_tile_width + gap)).floor() as usize).max(1);
            let tile_w = (col.w() - gap * (per_row as f32 - 1.0)) / per_row as f32;
            let h = c.dossier_tile_height;
            for (i, item) in items.iter().enumerate() {
                let x = col.x0 + (tile_w + gap) * (i % per_row) as f32;
                let y = col.y + (h + c.dossier_tile_row_gap) * (i / per_row) as f32;
                let icon = Rect::new(x, y, x + c.dossier_trait_icon_width, y + c.dossier_trait_icon_height);
                pen.picture(Key::of(("leader dossier trait art", i)), icon, item.art.as_ref(), "");
                let (name, missing) = text_shown(TRAITS, &item.name);
                let tx = icon.x1 + c.dossier_icon_gap;
                pen.line(Key::of(("leader dossier trait", i)), &name, TypeRole::Label, if missing { ColourRole::TextTertiary } else { ColourRole::TextSecondary }, tx, y, h, Some((x + tile_w - tx).max(0.0)));
                pen.node(Key::of(("leader dossier trait", i)), egui::accesskit::Role::ListItem, false, &name, Some(item.date.detail_label()), Rect::new(x, y, x + tile_w, y + h));
            }
            let rows = items.len().div_ceil(per_row) as f32;
            col.y += rows * h + (rows - 1.0).max(0.0) * c.dossier_tile_row_gap + c.dossier_fold_pad;
        }
    }
}

fn training(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &leaders::Held, dossier: &CommanderDossier, col: &mut Column) {
    let c = &styles.chrome;
    let count = match &dossier.training {
        TrainingRead::Available(items) => Some(items.len()),
        TrainingRead::Missing(_) => None,
    };
    if !fold_head(pen, frame, styles, held, col, Fold::Training, TRAIT_EXPERIENCE, count) {
        return;
    }
    match &dossier.training {
        TrainingRead::Missing(why) => missing_line(pen, styles, col, Key::of("leader dossier training missing"), TRAIT_EXPERIENCE, why.as_str()),
        TrainingRead::Available(items) if items.is_empty() => {
            let h = c.dossier_fact_height;
            pen.line(Key::of("leader dossier no training"), NO_TRAINING, TypeRole::Label, ColourRole::TextSecondary, col.x0, col.y, h, None);
            pen.node(Key::of("leader dossier no training"), egui::accesskit::Role::ListItem, false, TRAIT_EXPERIENCE, Some(NO_TRAINING.to_owned()), Rect::new(col.x0, col.y, col.x1, col.y + h));
            col.y += h + c.dossier_tile_row_gap;
        }
        TrainingRead::Available(items) => {
            let h = c.dossier_band_height;
            let figure_w = c.dossier_figure_width;
            let gap = c.dossier_icon_gap;
            let icon_w = c.dossier_trait_icon_width;
            let flexible = (col.w() - icon_w - figure_w - gap - gap - gap).max(0.0);
            let name_w = flexible * c.dossier_name_ratio;
            for (i, item) in items.iter().enumerate() {
                let y = col.y;
                let icon = Rect::new(col.x0, y + half(h - c.dossier_trait_icon_height), col.x0 + icon_w, y + half(h + c.dossier_trait_icon_height));
                pen.picture(Key::of(("leader dossier training art", i)), icon, item.art.as_ref(), "");
                let (name, missing) = text_shown(TRAIT_EXPERIENCE, &item.name);
                let nx = icon.x1 + gap;
                pen.line(Key::of(("leader dossier training", i)), &name, TypeRole::Label, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, nx, y, h, Some(name_w));
                let bar_x = nx + name_w + gap;
                let bar_x1 = col.x1 - figure_w - gap;
                let bar_h = c.dossier_bar_height;
                pen.bar(Key::of(("leader dossier training bar", i)), Rect::new(bar_x, y + half(h - bar_h), bar_x1.max(bar_x), y + half(h + bar_h)), item.experience.progress);
                let (figure, fig_missing) = experience_figure(&name, &item.experience);
                pen.right(Key::of(("leader dossier training figure", i)), &figure, TypeRole::FigureStrong, if fig_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, col.x1, y, h);
                let spoken = spoken_experience(&item.experience, &figure);
                pen.node(Key::of(("leader dossier training", i)), egui::accesskit::Role::ListItem, false, &name, Some(spoken), Rect::new(col.x0, y, col.x1, y + h));
                col.y += h;
            }
            col.y += half(c.dossier_fold_pad);
        }
    }
}

fn service(pen: &mut Pen<'_>, frame: &Frame, styles: &FamilyStyles, held: &leaders::Held, dossier: &CommanderDossier, col: &mut Column) {
    let c = &styles.chrome;
    if !fold_head(pen, frame, styles, held, col, Fold::Service, SERVICE, None) {
        return;
    }
    let mut facts: Vec<(String, String, bool)> = Vec::new();
    let (start, start_missing) = service_start(&dossier.service_start);
    facts.push((IN_SERVICE.to_owned(), start, start_missing));
    match &dossier.assignments.current_missing {
        Some(why) => {
            app_details::missing::met(COMMAND, why.as_str(), None);
            facts.push((COMMAND.to_owned(), NOT_RECORDED.to_owned(), true));
        }
        None if dossier.assignments.current.is_empty() => facts.push((COMMAND.to_owned(), NO_COMMAND.to_owned(), false)),
        None => {
            for entry in &dossier.assignments.current {
                let (name, missing) = text_shown(COMMAND, &entry.name);
                facts.push((COMMAND.to_owned(), name, missing));
                facts.push((COMMANDING_SINCE.to_owned(), format_day(entry.start), false));
            }
        }
    }
    for entry in &dossier.assignments.past {
        let (name, missing) = text_shown(EARLIER_COMMAND, &entry.name);
        facts.push((name, assignment_dates(entry), missing));
    }
    let h = c.dossier_fact_height;
    let last = facts.len().saturating_sub(1);
    for (i, (label, value, missing)) in facts.into_iter().enumerate() {
        let y = col.y;
        let value_w = pen.right(Key::of(("leader dossier fact value", i)), &value, TypeRole::FigureStrong, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, col.x1, y, h);
        let label_x1 = col.x1 - value_w - half(c.dossier_column_gap);
        pen.line(Key::of(("leader dossier fact", i)), &label, TypeRole::Label, ColourRole::TextSecondary, col.x0, y, h, Some((label_x1 - col.x0).max(0.0)));
        if i != last {
            pen.rule(Key::of(("leader dossier fact rule", i)), col.x0, label_x1, y + h);
            pen.rule(Key::of(("leader dossier fact value rule", i)), col.x1 - value_w, col.x1, y + h);
        }
        pen.node(Key::of(("leader dossier fact", i)), egui::accesskit::Role::ListItem, false, &label, Some(value), Rect::new(col.x0, y, col.x1, y + h));
        col.y += h;
    }
    col.y += c.dossier_fold_pad;
}

fn hero(pen: &mut Pen<'_>, styles: &FamilyStyles, dossier: &CommanderDossier, country_name: Option<&str>, x0: f32, x1: f32, top: f32) -> f32 {
    let c = &styles.chrome;
    let f = &styles.frame;
    let portrait = Rect::new(x0, top, x0 + c.dossier_portrait_width, top + c.dossier_portrait_height);
    let radius = pen.tokens.radius.get(c.control_radius);
    let look = widget_core::flag::Look { tokens: pen.tokens, styles: pen.kit.styles, atlas: pen.art };
    pen.wants.extend(app_details::details::controls::picture(&mut pen.b, &look, Key::of("leader dossier portrait"), portrait, dossier.portrait.as_ref(), "", radius));
    let portrait_value = dossier.portrait.as_ref().filter(|_| dossier.portrait_missing.is_none()).map(|a| a.short.to_string());
    pen.node(Key::of("leader dossier portrait"), egui::accesskit::Role::Image, false, PORTRAIT, portrait_value, portrait);

    let gap = c.dossier_skill_gap;
    let line_h = c.dossier_row_height;
    let name_h = c.dossier_name_height;
    let skills_y = top + half(half(c.dossier_portrait_height) - name_h);
    let battles_y = top + half(c.dossier_portrait_height);
    let mut right = x1;
    let fought = whole_of(&dossier.combat.fought);
    let won = whole_of(&dossier.combat.won);
    let lost = whole_of(&dossier.combat.lost);
    if fought.is_none()
        && let Some(why) = dossier.combat.fought.reason()
    {
        app_details::missing::met(BATTLES, why.as_str(), None);
    }
    let mut battles_left = x1;
    for (i, (value, label)) in [(lost, LOST), (won, WON), (fought, BATTLES)].into_iter().enumerate() {
        let k = Key::of(("leader dossier record", i));
        let lw = pen.right(k.child("label"), label, TypeRole::Label, ColourRole::TextTertiary, battles_left, battles_y, line_h);
        let shown = value.map_or_else(|| NOT_RECORDED.to_owned(), format_int);
        let vw = pen.right(k, &shown, TypeRole::LabelStrong, if value.is_some() { ColourRole::TextPrimary } else { ColourRole::TextTertiary }, battles_left - lw - c.dossier_word_gap, battles_y, line_h);
        let left = battles_left - lw - c.dossier_word_gap - vw;
        pen.node(k, egui::accesskit::Role::ListItem, false, label, Some(shown), Rect::new(left, battles_y, battles_left, battles_y + line_h));
        battles_left = left - gap;
    }
    let mut skills_left = x1;
    for (i, comp) in dossier.components.iter().enumerate().rev() {
        let k = Key::of(("leader dossier skill", i));
        let (shown, missing) = match whole_of(&comp.value) {
            Some(n) => (format_int(n), false),
            None => {
                if let Some(why) = comp.value.reason() {
                    app_details::missing::met(comp.label, why.as_str(), None);
                }
                (NOT_RECORDED.to_owned(), true)
            }
        };
        let vw = pen.right(k, &shown, TypeRole::FigureStrong, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, skills_left, skills_y, name_h);
        let ix1 = skills_left - vw - c.dossier_word_gap;
        let icon = Rect::new(ix1 - c.dossier_skill_icon_width, skills_y + half(name_h - c.dossier_skill_icon_height), ix1, skills_y + half(name_h + c.dossier_skill_icon_height));
        let sprite = dataset::art::sprite(&format!("{SKILL_SPRITE}{}", comp.label.to_ascii_lowercase()), comp.label);
        pen.picture(k.child("icon"), icon, Some(&sprite), comp.label);
        pen.node(k, egui::accesskit::Role::ListItem, false, comp.label, Some(shown), Rect::new(icon.x0, skills_y, skills_left, skills_y + name_h));
        skills_left = icon.x0 - gap;
    }
    right = right.min(skills_left.min(battles_left) + gap);
    if let Some(skill) = whole_of(&dossier.skill) {
        let level = Rect::new(right - gap - c.dossier_level_width, top, right - gap, top + c.dossier_level_height);
        let badge = dataset::art::sprite(SKILL_BADGE, "");
        pen.picture(Key::of("leader dossier level"), level, Some(&badge), "");
        let face = Rect::new(level.x0, level.y0, level.x1, level.y0 + level.height() * c.dossier_level_face_ratio);
        let shaped = pen.shape(&skill.to_string(), TypeRole::FigureStrong, None);
        let on_badge = pen.ink(ColourRole::FillInkLight);
        pen.b.text(Key::of("leader dossier level value"), Point::new(face.x0 + half(face.width() - shaped.width), baseline(face.y0, face.height(), &shaped)), &shaped, on_badge);
        let spoken = whole_of(&dossier.max_skill).map_or_else(|| skill.to_string(), |max| format!("{skill} / {max}"));
        pen.node(Key::of("leader dossier level"), egui::accesskit::Role::ListItem, false, SKILL, Some(spoken), level);
        right = level.x0;
    } else if let Some(why) = dossier.skill.reason() {
        app_details::missing::met(SKILL, why.as_str(), None);
    }

    let id_x = portrait.x1 + gap;
    let id_w = (right - gap - id_x).max(0.0);
    let mut y = top;
    let (name, name_missing) = text_shown(COMMANDER, &dossier.name);
    pen.line(Key::of("leader dossier name"), &name, f.title_font, if name_missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, id_x, y, name_h, Some(id_w));
    pen.node(Key::of("leader dossier name"), egui::accesskit::Role::ListItem, false, COMMANDER, Some(name), Rect::new(id_x, y, id_x + id_w, y + name_h));
    y += name_h;
    let (rank, rank_missing) = text_shown(RANK, &dossier.rank);
    let (country, country_missing) = match country_name {
        Some(name) => (name.to_owned(), false),
        None => text_shown(COUNTRY, &dossier.country),
    };
    let mut x = id_x;
    let rank_shown = format!("{rank} ·");
    let rw = pen.line(Key::of("leader dossier rank"), &rank_shown, TypeRole::Label, if rank_missing { ColourRole::Missing } else { ColourRole::TextTertiary }, x, y, line_h, Some(id_w));
    x += rw + c.dossier_word_gap;
    if let Some(flag) = &dossier.flag {
        let fy = y + half(line_h - c.dossier_flag_height);
        let rect = Rect::new(x, fy, x + c.dossier_flag_width, fy + c.dossier_flag_height);
        pen.picture(Key::of("leader dossier flag"), rect, Some(flag), &flag.short);
        x = rect.x1 + c.dossier_word_gap;
    }
    pen.line(Key::of("leader dossier country"), &country, TypeRole::Label, if country_missing { ColourRole::Missing } else { ColourRole::TextTertiary }, x, y, line_h, Some((id_x + id_w - x).max(0.0)));
    pen.node(Key::of("leader dossier rank"), egui::accesskit::Role::ListItem, false, RANK, Some(rank), Rect::new(id_x, y, id_x + id_w, y + line_h));
    pen.node(Key::of("leader dossier country"), egui::accesskit::Role::ListItem, false, COUNTRY, Some(country), Rect::new(id_x, y, id_x + id_w, y + line_h));
    y += line_h;
    if let Some(status) = &dossier.status {
        let dot = f.live_dot_size;
        let dy = y + half(line_h - dot);
        let accent = pen.ink(ColourRole::Accent);
        pen.b.rect(Key::of("leader dossier status dot"), Rect::new(id_x, dy, id_x + dot, dy + dot), &RectStyle::fill(accent).radius(half(dot)));
        pen.line(Key::of("leader dossier status"), status, TypeRole::Label, ColourRole::TextSecondary, id_x + dot + c.dossier_word_gap, y, line_h, Some(id_w));
        pen.node(Key::of("leader dossier status"), egui::accesskit::Role::Label, false, STATUS, Some(status.clone()), Rect::new(id_x, y, id_x + id_w, y + line_h));
        y += line_h;
    }
    y.max(portrait.y1).max(top + c.dossier_level_height)
}

fn experience(pen: &mut Pen<'_>, styles: &FamilyStyles, dossier: &CommanderDossier, x0: f32, x1: f32, y: f32) -> f32 {
    let c = &styles.chrome;
    let h = c.dossier_band_height;
    pen.rule(Key::of("leader dossier experience rule"), x0, x1, y);
    let k = Key::of("leader dossier experience");
    let lw = pen.line(k.child("label"), EXPERIENCE, TypeRole::Label, ColourRole::TextSecondary, x0, y, h, None);
    let (figure, missing) = experience_figure(EXPERIENCE, &dossier.experience);
    let fw = pen.right(k, &figure, TypeRole::FigureStrong, if missing { ColourRole::TextTertiary } else { ColourRole::TextPrimary }, x1, y, h);
    let gap = half(c.dossier_column_gap);
    let bar_h = c.dossier_bar_height;
    pen.bar(k.child("bar"), Rect::new(x0 + lw + gap, y + half(h - bar_h), (x1 - fw - gap).max(x0 + lw + gap), y + half(h + bar_h)), dossier.experience.progress);
    let spoken = spoken_experience(&dossier.experience, &figure);
    pen.node(k, egui::accesskit::Role::ListItem, false, EXPERIENCE, Some(spoken), Rect::new(x0, y, x1, y + h));
    y + h
}

pub fn lay(paint: &Paint<'_>, size: (f32, f32), tokens: &Tokens, styles: &FamilyStyles, text: &dyn TextMeasure, art: &dyn ArtAtlas) -> Laid {
    let Paint { held, read, pin_refused, country_name, columns } = *paint;
    let c = &styles.chrome;
    let (w, h) = size;
    let mut pen = Pen { b: SceneBuilder::new(), hits: Vec::new(), nodes: Vec::new(), states: Vec::new(), kit: Kit { tokens, styles, text }, wants: Vec::new(), tokens, text, art };
    let frame = Frame { focus: held.focus, keys: held.keys, pointer: held.pointer };
    plate(&mut pen.b, Key::of("leader dossier plate"), Rect::new(0.0, 0.0, w, h), tokens, tokens.radius.get(c.overlay_radius), true);
    let head = header(&mut pen, &frame, styles, held, read, pin_refused, w);
    let body = Rect::new(0.0, head.height, w, h);
    pen.hits.push((body, Hit::Body));
    let clip = pen.b.clip(body);
    pen.b.set_clip(clip);
    let pad = c.dossier_pad;
    let x0 = pad;
    let x1 = (w - pad).max(x0);
    let top = head.height + c.dossier_pad_top - held.scroll;
    let mut y = top;
    match read {
        None | Some(Read::Loading) => {
            pen.line(Key::of("leader dossier loading"), READING_DOSSIER, TypeRole::Body, ColourRole::TextSecondary, x0, y, c.dossier_fact_height, Some(x1 - x0));
            pen.node(Key::of("leader dossier loading"), egui::accesskit::Role::Label, false, BUSY, None, Rect::new(x0, y, x1, y + c.dossier_fact_height));
            y += c.dossier_fact_height;
        }
        Some(Read::Missing(why) | Read::Unsupported(why)) => {
            app_details::missing::met("Commander Dossier", why, None);
            pen.line(Key::of("leader dossier missing"), NOT_RECORDED, TypeRole::Body, ColourRole::TextSecondary, x0, y, c.dossier_fact_height, Some(x1 - x0));
            pen.node(Key::of("leader dossier missing"), egui::accesskit::Role::Label, false, NOT_RECORDED, None, Rect::new(x0, y, x1, y + c.dossier_fact_height));
            y += c.dossier_fact_height;
        }
        Some(Read::Empty) => {
            pen.line(Key::of("leader dossier empty"), native_land::detail::leaders::NOT_SERVING, TypeRole::Body, ColourRole::TextSecondary, x0, y, c.dossier_fact_height, Some(x1 - x0));
            y += c.dossier_fact_height;
        }
        Some(Read::Failed(why)) => {
            pen.line(Key::of("leader dossier failed"), why, TypeRole::Body, ColourRole::TextNegative, x0, y, c.dossier_fact_height, Some(x1 - x0));
            pen.node(Key::of("leader dossier failed"), egui::accesskit::Role::Label, false, why, None, Rect::new(x0, y, x1, y + c.dossier_fact_height));
            y += c.dossier_fact_height + c.dossier_tile_row_gap;
            let retry = Rect::new(x0, y, (x0 + c.dossier_retry_width).min(x1), y + c.dossier_retry_height);
            let kit = pen.kit;
            let (node, _) = app_details::details::controls::button(&mut pen.b, &kit.look(), &app_details::details::controls::Button { key: key(Hit::Retry), rect: retry, label: TRY_AGAIN, name: TRY_AGAIN, face: app_details::details::controls::Face::Action, enabled: true, focused: frame.ring(Hit::Retry) });
            pen.nodes.push(node);
            pen.hits.push((retry, Hit::Retry));
            y += c.dossier_retry_height;
        }
        Some(Read::Ready(dossier)) => {
            y = hero(&mut pen, styles, dossier, country_name, x0, x1, y) + c.dossier_pad_top;
            y = experience(&mut pen, styles, dossier, x0, x1, y);
            match columns {
                DossierColumns::One => {
                    let mut col = Column { x0, x1, y };
                    traits(&mut pen, &frame, styles, held, dossier, &mut col);
                    training(&mut pen, &frame, styles, held, dossier, &mut col);
                    service(&mut pen, &frame, styles, held, dossier, &mut col);
                    y = col.y;
                }
                DossierColumns::Two => {
                    let mid = half(x0 + x1);
                    let half_gap = half(c.dossier_column_gap);
                    let mut left = Column { x0, x1: mid - half_gap, y };
                    let mut right = Column { x0: mid + half_gap, x1, y };
                    traits(&mut pen, &frame, styles, held, dossier, &mut left);
                    training(&mut pen, &frame, styles, held, dossier, &mut right);
                    service(&mut pen, &frame, styles, held, dossier, &mut right);
                    y = left.y.max(right.y);
                }
            }
        }
    }
    let content_height = (y - top + c.dossier_pad_top).max(0.0);
    pen.b.set_clip(ClipId::WIDGET);
    menu(&mut pen, &frame, styles, held, columns, career_of(read), w, head.height - c.widget_menu_pad);
    Laid { build: pen.b.finish(), hits: pen.hits, nodes: pen.nodes, states: pen.states, body, content_height, wants: pen.wants }
}
