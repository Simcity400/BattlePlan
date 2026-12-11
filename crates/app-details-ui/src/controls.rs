use chrome_controls::scene::{self, Live, Paint};
use scene_marks::{Key, Point, Rect, SceneBuilder, TextMeasure};
use scene_style::{FamilyStyles, Tokens};
pub use widget_core::icons::Icon;
use widget_core::icons::draw_marks;

use app_base::access::{Control, Node};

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
    b.text(button.key, Point::new(x, widget_core::ctx::baseline(button.rect.y0, button.rect.height(), &shaped)), &shaped, ink);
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

pub fn flag(b: &mut SceneBuilder, look: &widget_core::flag::Look<'_>, key: Key, rect: Rect, art: Option<&widget_data::art::Art>, fallback: &str) -> widget_core::flag::Wanted {
    let missing = widget_core::flag::missing(fallback);
    widget_core::flag::flag(b, look, key, rect, art.unwrap_or(&missing))
}

pub fn picture(b: &mut SceneBuilder, look: &widget_core::flag::Look<'_>, key: Key, rect: Rect, art: Option<&widget_data::art::Art>, fallback: &str, radius: f32) -> widget_core::flag::Wanted {
    let missing = widget_data::art::Art::missing(fallback, widget_data::art::ART_UNSHOWN);
    widget_core::flag::art_in(b, look, key, rect, art.unwrap_or(&missing), radius, widget_core::flag::Tone::FULL)
}
