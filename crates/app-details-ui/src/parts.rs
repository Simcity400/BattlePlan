use app_kit::access::{Control, Node};
use crate::controls::{self, Icon};
use chrome_controls::scene::{self, Live, Paint};
use scene_marks::{Key, Point, Rect, SceneBuilder, TextMeasure};
use scene_style::{FamilyStyles, Tokens};

#[derive(Clone, Copy)]
pub struct Kit<'a> {
    pub tokens: &'a Tokens,
    pub styles: &'a FamilyStyles,
    pub text: &'a dyn TextMeasure,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    pub hovered: bool,
    pub pressed: bool,
}

impl<'a> Kit<'a> {
    pub fn scrollbar(&self, b: &mut SceneBuilder, body: Rect, scroll: f32, height: f32) {
        let frame = &self.styles.frame;
        let Some(rail) = widget_core::list::Rail::inset_down(body, scroll, height, self.styles) else { return };
        for (key, rect, ink) in [("detail track", rail.track, frame.rail_track), ("detail thumb", rail.thumb, frame.rail_mark)] {
            b.rect(Key::of(key), rect, &scene_marks::RectStyle::fill(self.tokens.colour(ink).into()).radius(half(frame.rail_width)));
        }
    }

    fn paint(&self) -> Paint<'a> {
        Paint { c: &self.styles.chrome, tokens: self.tokens, scale: 1.0, opacity: 1.0 }
    }

    pub fn look(&self) -> controls::Look<'a> {
        controls::Look { tokens: self.tokens, styles: self.styles, text: self.text }
    }

    #[expect(clippy::too_many_arguments, reason = "one header icon button: its key, place, glyph, name and three states")]
    pub fn icon_button(&self, b: &mut SceneBuilder, key: Key, rect: Rect, icon: Icon, name: &str, enabled: bool, focused: bool, pointer: Pointer) -> Node {
        let live = Live { hovered: pointer.hovered, pressed: pointer.pressed, ring: focused, held: !enabled, ..Default::default() };
        scene::icon_button(b, &self.paint(), key.child("face"), rect, false, live);
        let ink = if enabled { scene::icon_ink(&self.styles.chrome, false, live) } else { self.styles.chrome.quiet_ink };
        controls::glyph(b, &self.look(), key, rect, icon, ink);
        Node { key, parent: None, role: egui::accesskit::Role::Button, actionable: enabled, name: name.to_owned(), value: None, bounds: rect }
    }

    pub fn chip(&self, b: &mut SceneBuilder, key: Key, rect: Rect, pointer: Pointer, focused: bool) {
        let live = Live { hovered: pointer.hovered, pressed: pointer.pressed, ring: focused, held: false, ..Default::default() };
        scene::button(b, &self.paint(), key.child("face"), rect, chrome_controls::Kind::Secondary, live);
    }

    pub fn play(&self, b: &mut SceneBuilder, key: Key, rect: Rect, playable: bool, pointer: Pointer, focused: bool) {
        let live = Live { hovered: pointer.hovered, pressed: pointer.pressed, ring: focused, held: !playable, ..Default::default() };
        let kind = if playable { chrome_controls::Kind::Primary } else { chrome_controls::Kind::Secondary };
        scene::button(b, &self.paint(), key.child("face"), rect, kind, live);
    }

    pub fn slider_thumb(&self) -> f32 {
        chrome_controls::metrics::slider(&self.styles.chrome, chrome_controls::Density::Regular).thumb
    }

    pub fn slider(&self, b: &mut SceneBuilder, key: Key, rect: Rect, at: f32, live: Live) {
        scene::slider(b, &self.paint(), key, rect, at, live);
    }

    pub fn busy(&self, b: &mut SceneBuilder, key: Key, area: Rect, phase: f32) {
        let frame = &self.styles.frame;
        let ink: scene_marks::Color = self.tokens.colour(frame.busy_mark).into();
        let dots = widget_core::states::busy_dots_of(area, frame);
        for (at, dot) in dots.iter().enumerate() {
            let turn = (phase + widget_core::states::busy_phase(at, dots.len())).fract() * std::f32::consts::TAU;
            let lit = frame.busy_low_opacity + (1.0 - frame.busy_low_opacity) * half(1.0 + turn.cos());
            b.rect(key.child(at), *dot, &scene_marks::RectStyle::fill(ink.with_alpha(lit)).radius(widget_core::states::busy_dot_radius(*dot)));
        }
    }

    pub fn track(&self, b: &mut SceneBuilder, key: Key, rect: Rect) {
        scene::track(b, &self.paint(), key, rect);
    }

    #[expect(clippy::too_many_arguments, reason = "one segment: its key, place, label, name and four states")]
    pub fn segment(&self, b: &mut SceneBuilder, key: Key, rect: Rect, label: &str, name: &str, selected: bool, enabled: bool, hovered: bool, focused: bool) -> (Node, Control) {
        let live = Live { hovered, ring: focused, held: !enabled, ..Live::default() };
        let p = self.paint();
        let c = &self.styles.chrome;
        scene::segment(b, &p, key.child("face"), rect, selected, live);
        let mut ink = p.ink(scene::segment_ink(c, selected, live));
        if !enabled {
            ink = ink.with_alpha(f32::from(ink.a()) / f32::from(u8::MAX) * c.disabled_opacity);
        }
        let shaped = self.text.shape(label, &self.tokens.type_scale.get(c.tab_font), Some(rect.width()));
        let x = rect.x0 + half(rect.width() - shaped.width).max(0.0);
        b.text(key, Point::new(x, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, ink);
        let node = Node { key, parent: None, role: egui::accesskit::Role::Tab, actionable: enabled, name: name.to_owned(), value: None, bounds: rect };
        (node, Control::selected(key, selected))
    }

    pub fn row(&self, b: &mut SceneBuilder, key: Key, rect: Rect, label: &str, selected: bool, hovered: bool, focused: bool) -> (Node, Control) {
        let live = Live { hovered, ring: focused, ..Live::default() };
        let p = self.paint();
        let c = &self.styles.chrome;
        scene::row(b, &p, key.child("face"), rect, selected, false, live);
        let pad = c.widget_menu_row_pad_x;
        let glyph = c.widget_menu_icon_size;
        let room = (rect.width() - twice(pad) - glyph - c.widget_menu_row_gap).max(0.0);
        let shaped = self.text.shape(label, &self.tokens.type_scale.get(scene::row_font(selected)), Some(room));
        b.text(key, Point::new(rect.x0 + pad, widget_core::ctx::baseline(rect.y0, rect.height(), &shaped)), &shaped, p.ink(c.row_ink));
        if selected {
            let (x1, cy) = (rect.x1 - pad, half(rect.y0 + rect.y1));
            widget_core::icons::draw_marks(b, key.child("check"), Rect::new(x1 - glyph, cy - half(glyph), x1, cy + half(glyph)), Icon::Check, p.ink(c.shell_tint_ink));
        }
        let node = Node { key, parent: None, role: egui::accesskit::Role::MenuItemRadio, actionable: true, name: label.to_owned(), value: None, bounds: rect };
        (node, Control::selected(key, selected))
    }

    pub fn ring(&self, b: &mut SceneBuilder, key: Key, rect: Rect) {
        controls::ring(b, &self.look(), key, rect);
    }
}

pub fn half(v: f32) -> f32 {
    f32::midpoint(v, 0.0)
}

pub fn twice(v: f32) -> f32 {
    v + v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Middle,
    End,
}

impl Align {
    pub fn of(self, width: f32) -> f32 {
        match self {
            Align::Start => 0.0,
            Align::Middle => half(width),
            Align::End => width,
        }
    }
}
