use chrome_controls::scene::{self, Live, Paint};
use scene_marks::{Key, Point, Rect, SceneBuilder, TextMeasure};
use scene_style::{FamilyStyles, Tokens};
pub use widget_core::icons::Icon;
use widget_core::icons::draw_marks;

use crate::access::{Control, Node};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Choice { selected: bool },
    Option { selected: bool },
    Toggle { pressed: bool },
    Action,
}

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub tokens: &'a Tokens,
    pub styles: &'a FamilyStyles,
    pub text: &'a dyn TextMeasure,
}

impl<'a> Look<'a> {
    fn paint(&self) -> Paint<'a> {
        Paint { c: &self.styles.chrome, tokens: self.tokens, scale: 1.0, opacity: 1.0 }
    }
}

#[derive(Clone, Copy)]
pub struct Button<'a> {
    pub key: Key,
    pub rect: Rect,
    pub label: &'a str,
    pub name: &'a str,
    pub face: Face,
    pub enabled: bool,
    pub focused: bool,
}

pub fn button(b: &mut SceneBuilder, look: &Look<'_>, button: &Button<'_>) -> (Node, Option<Control>) {
    let c = &look.styles.chrome;
    let p = look.paint();
    let live = Live { ring: button.focused, held: !button.enabled, ..Live::default() };
    let (role, ink) = match button.face {
        Face::Choice { selected } | Face::Option { selected } | Face::Toggle { pressed: selected } => {
            scene::tab(b, &p, button.key.child("face"), button.rect, selected, live);
            (c.tab_font, if selected { c.tab_selected_ink } else { c.tab_ink })
        }
        Face::Action => {
            scene::button(b, &p, button.key.child("face"), button.rect, chrome_controls::Kind::Secondary, live);
            (c.button_font, chrome_controls::button::ink(c, chrome_controls::Kind::Secondary))
        }
    };
    let ink = if button.enabled { p.ink(ink) } else { p.ink(ink).with_alpha(f32::from(p.ink(ink).a()) / f32::from(u8::MAX) * c.disabled_opacity) };
    let style = look.tokens.type_scale.get(role);
    let shaped = look.text.shape(button.label, &style, Some(button.rect.width()));
    let x = button.rect.x0 + f32::midpoint(button.rect.width() - shaped.width, 0.0).max(0.0);
    b.text(button.key, Point::new(x, widget_data::ctx::baseline(button.rect.y0, button.rect.height(), &shaped)), &shaped, ink);
    let role = match button.face {
        Face::Choice { .. } => egui::accesskit::Role::Tab,
        Face::Option { .. } => egui::accesskit::Role::RadioButton,
        Face::Toggle { .. } | Face::Action => egui::accesskit::Role::Button,
    };
    let node = Node { key: button.key, parent: None, role, actionable: button.enabled, name: button.name.to_owned(), value: None, bounds: button.rect };
    let control = match button.face {
        Face::Choice { selected } => Some(Control::selected(button.key, selected)),
        Face::Option { selected } | Face::Toggle { pressed: selected } => Some(Control::pressed(button.key, selected)),
        Face::Action => None,
    };
    (node, control)
}

#[derive(Clone, Copy)]
pub struct IconButton<'a> {
    pub key: Key,
    pub rect: Rect,
    pub icon: Icon,
    pub name: &'a str,
    pub enabled: bool,
    pub focused: bool,
}

pub fn icon_button(b: &mut SceneBuilder, look: &Look<'_>, button: &IconButton<'_>) -> Node {
    let c = &look.styles.chrome;
    let p = look.paint();
    let live = Live { ring: button.focused, held: !button.enabled, ..Live::default() };
    scene::icon_button(b, &p, button.key.child("face"), button.rect, false, live);
    glyph(b, look, button.key, button.rect, button.icon, if button.enabled { scene::icon_ink(c, false, live) } else { c.quiet_ink });
    Node { key: button.key, parent: None, role: egui::accesskit::Role::Button, actionable: button.enabled, name: button.name.to_owned(), value: None, bounds: button.rect }
}

pub fn glyph(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect, icon: Icon, ink: scene_style::ColourRole) {
    let size = chrome_controls::metrics::icon_button(&look.styles.chrome, chrome_controls::Density::Regular).glyph;
    let (cx, cy) = (f32::midpoint(rect.x0, rect.x1), f32::midpoint(rect.y0, rect.y1));
    let half = f32::midpoint(size, 0.0);
    draw_marks(b, key.child("glyph"), Rect::new(cx - half, cy - half, cx + half, cy + half), icon, look.paint().ink(ink));
}

pub fn ring(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect) {
    scene::ring(b, &look.paint(), key, rect, look.tokens.radius.get(look.styles.chrome.chip_radius), false);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    pub hovered: bool,
    pub pressed: bool,
}

pub fn icon_button_at(b: &mut SceneBuilder, look: &Look<'_>, button: &IconButton<'_>, pointer: Pointer) -> Node {
    let c = &look.styles.chrome;
    let p = look.paint();
    let live = Live { hovered: pointer.hovered, pressed: pointer.pressed, ring: button.focused, held: !button.enabled };
    scene::icon_button(b, &p, button.key.child("face"), button.rect, false, live);
    glyph(b, look, button.key, button.rect, button.icon, if button.enabled { scene::icon_ink(c, false, live) } else { c.quiet_ink });
    Node { key: button.key, parent: None, role: egui::accesskit::Role::Button, actionable: button.enabled, name: button.name.to_owned(), value: None, bounds: button.rect }
}

pub fn chip_face(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect, pointer: Pointer, focused: bool) {
    let live = Live { hovered: pointer.hovered, pressed: pointer.pressed, ring: focused, held: false };
    scene::button(b, &look.paint(), key.child("face"), rect, chrome_controls::Kind::Secondary, live);
}

pub fn track(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect) {
    scene::track(b, &look.paint(), key, rect);
}

#[derive(Clone, Copy)]
pub struct Segment<'a> {
    pub key: Key,
    pub rect: Rect,
    pub label: &'a str,
    pub name: &'a str,
    pub selected: bool,
    pub enabled: bool,
    pub hovered: bool,
    pub focused: bool,
}

pub fn segment(b: &mut SceneBuilder, look: &Look<'_>, segment: &Segment<'_>) -> (Node, Control) {
    let c = &look.styles.chrome;
    let p = look.paint();
    let live = Live { hovered: segment.hovered, ring: segment.focused, held: !segment.enabled, ..Live::default() };
    scene::segment(b, &p, segment.key.child("face"), segment.rect, segment.selected, live);
    let role = if segment.selected { c.tab_selected_ink } else { c.tab_ink };
    let ink = if segment.enabled { p.ink(role) } else { p.ink(role).with_alpha(f32::from(p.ink(role).a()) / f32::from(u8::MAX) * c.disabled_opacity) };
    let style = look.tokens.type_scale.get(c.tab_font);
    let shaped = look.text.shape(segment.label, &style, Some(segment.rect.width()));
    let x = segment.rect.x0 + f32::midpoint(segment.rect.width() - shaped.width, 0.0).max(0.0);
    b.text(segment.key, Point::new(x, widget_data::ctx::baseline(segment.rect.y0, segment.rect.height(), &shaped)), &shaped, ink);
    let node = Node { key: segment.key, parent: None, role: egui::accesskit::Role::Tab, actionable: segment.enabled, name: segment.name.to_owned(), value: None, bounds: segment.rect };
    (node, Control::selected(segment.key, segment.selected))
}

#[derive(Clone, Copy)]
pub struct Row<'a> {
    pub key: Key,
    pub rect: Rect,
    pub label: &'a str,
    pub selected: bool,
    pub hovered: bool,
    pub focused: bool,
}

pub fn row(b: &mut SceneBuilder, look: &Look<'_>, row: &Row<'_>) -> (Node, Control) {
    let c = &look.styles.chrome;
    let p = look.paint();
    let live = Live { hovered: row.hovered, ring: row.focused, ..Live::default() };
    scene::row(b, &p, row.key.child("face"), row.rect, row.selected, false, live);
    let pad = c.widget_menu_row_pad_x;
    let glyph_size = c.widget_menu_icon_size;
    let style = look.tokens.type_scale.get(c.button_font);
    let room = (row.rect.width() - pad - pad - glyph_size).max(0.0);
    let shaped = look.text.shape(row.label, &style, Some(room));
    b.text(row.key, Point::new(row.rect.x0 + pad, widget_data::ctx::baseline(row.rect.y0, row.rect.height(), &shaped)), &shaped, p.ink(c.row_ink));
    if row.selected {
        let x1 = row.rect.x1 - pad;
        let cy = f32::midpoint(row.rect.y0, row.rect.y1);
        let half = f32::midpoint(glyph_size, 0.0);
        draw_marks(b, row.key.child("check"), Rect::new(x1 - glyph_size, cy - half, x1, cy + half), Icon::Check, p.ink(scene_style::ColourRole::Accent));
    }
    let node = Node { key: row.key, parent: None, role: egui::accesskit::Role::MenuItemRadio, actionable: true, name: row.label.to_owned(), value: None, bounds: row.rect };
    (node, Control::selected(row.key, row.selected))
}

pub fn play_face(b: &mut SceneBuilder, look: &Look<'_>, key: Key, rect: Rect, playable: bool, pointer: Pointer, focused: bool) {
    let live = Live { hovered: pointer.hovered, pressed: pointer.pressed, ring: focused, held: !playable };
    let kind = if playable { chrome_controls::Kind::Primary } else { chrome_controls::Kind::Secondary };
    scene::button(b, &look.paint(), key.child("face"), rect, kind, live);
}

pub fn flag(b: &mut SceneBuilder, look: &widget_core::flag::Look<'_>, key: Key, rect: Rect, art: Option<&widget_data::art::Art>, fallback: &str) -> widget_core::flag::Wanted {
    let missing = widget_core::flag::missing(fallback);
    widget_core::flag::flag(b, look, key, rect, art.unwrap_or(&missing))
}

pub fn picture(b: &mut SceneBuilder, look: &widget_core::flag::Look<'_>, key: Key, rect: Rect, art: Option<&widget_data::art::Art>, fallback: &str, radius: f32) -> widget_core::flag::Wanted {
    let missing = widget_data::art::Art::missing(fallback, widget_data::art::ART_UNSHOWN);
    widget_core::flag::art_in(b, look, key, rect, art.unwrap_or(&missing), radius)
}
