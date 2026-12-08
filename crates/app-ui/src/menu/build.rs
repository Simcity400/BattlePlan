use std::sync::Arc;

use egui::{Id, Response, Sense, Vec2, WidgetInfo, WidgetType};
use scene_style::{ColourRole, TypeRole};
use taffy::prelude::*;
use widget_core::art::Art;

use super::{Kind, Laid, Lines, Live, Look, Node};
use crate::components::{self as kit_ui, ConfirmChoice, Confirmation, Kind as ButtonKind, Kit, MenuItem, PopoverHeadingActions, PopoverHeadingOutcome, PopoverScope, Size as ButtonSize};
use crate::icons::Icon;

pub const CLEAR_SEARCH: &str = "Clear Search";

#[derive(Clone, Copy, Debug, Default)]
pub struct Marks<'a> {
    pub rules: &'a [usize],
    pub warn: &'a [(usize, &'a str)],
    pub find: Option<&'a str>,
}

pub struct Search {
    pub field: Response,
    pub cleared: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldExtras<'a> {
    pub icon: Option<Icon>,
    pub unit: Option<&'a str>,
    pub refused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticePress {
    Action,
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusPress {
    Press(kit_ui::Press),
    Dismiss,
}

pub struct Menu<'u> {
    pub ui: &'u mut egui::Ui,
    pub kit: Kit,
    pub scope: PopoverScope,
    nodes: Vec<Node>,
    stack: Vec<usize>,
    counts: Vec<u32>,
    prev: Arc<Laid>,
    origin: egui::Pos2,
    scrolls: Vec<Id>,
    groups: Vec<egui::Ui>,
    in_hit: u32,
    quiet: u32,
}

pub fn sq(w: f32, h: f32) -> Size<Dimension> {
    Size { width: length(w), height: length(h) }
}

pub fn pad(x: f32, y: f32) -> taffy::Rect<LengthPercentage> {
    taffy::Rect { left: length(x), right: length(x), top: length(y), bottom: length(y) }
}

pub fn row(gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: FlexDirection::Row, align_items: AlignItems::CENTER, gap: Size { width: length(gap), height: length(0.0) }, flex_shrink: 0.0, ..Default::default() }
}

pub fn column(gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: FlexDirection::Column, align_items: AlignItems::STRETCH, gap: Size { width: length(0.0), height: length(gap) }, flex_shrink: 0.0, ..Default::default() }
}

pub fn grow(style: Style) -> Style {
    Style { flex_grow: 1.0, flex_shrink: 1.0, flex_basis: length(0.0), min_size: Size { width: length(0.0), height: auto() }, ..style }
}

pub fn fixed(w: f32, h: f32) -> Style {
    Style { size: sq(w, h), flex_shrink: 0.0, ..Default::default() }
}

pub fn centred(style: Style) -> Style {
    Style { align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, ..style }
}

impl<'u> Menu<'u> {
    pub fn new(ui: &'u mut egui::Ui, kit: Kit, scope: PopoverScope, root: Id, style: Style, prev: Arc<Laid>, origin: egui::Pos2) -> Self {
        let node = Node { key: root, parent: None, style, kind: Kind::Box };
        Self { ui, kit, scope, nodes: vec![node], stack: vec![0], counts: vec![0], prev, origin, scrolls: Vec::new(), groups: Vec::new(), in_hit: 0, quiet: 0 }
    }

    pub fn finish(self) -> (Vec<Node>, PopoverScope) {
        (self.nodes, self.scope)
    }

    pub fn ctx(&self) -> egui::Context {
        self.ui.ctx().clone()
    }

    fn next_key(&mut self) -> Id {
        let parent = *self.stack.last().unwrap_or(&0);
        let n = self.counts[parent];
        self.counts[parent] += 1;
        self.nodes[parent].key.with(n)
    }

    fn put(&mut self, key: Id, style: Style, kind: Kind) -> usize {
        let parent = self.stack.last().copied();
        self.nodes.push(Node { key, parent, style, kind });
        self.counts.push(0);
        self.nodes.len() - 1
    }

    pub fn keyed(&mut self, key: Id, style: Style, kind: Kind) -> usize {
        self.put(key, style, kind)
    }

    pub fn add(&mut self, style: Style, kind: Kind) -> usize {
        let key = self.next_key();
        self.put(key, style, kind)
    }

    pub fn inside<R>(&mut self, at: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        self.stack.push(at);
        let inner = f(self);
        self.stack.pop();
        inner
    }

    pub fn boxed<R>(&mut self, style: Style, f: impl FnOnce(&mut Self) -> R) -> R {
        let at = self.add(style, Kind::Box);
        self.inside(at, f)
    }

    pub fn row<R>(&mut self, gap: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        self.boxed(row(gap), f)
    }

    pub fn column<R>(&mut self, gap: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        self.boxed(column(gap), f)
    }

    pub fn space(&mut self, height: f32) {
        self.add(Style { size: Size { width: auto(), height: length(height) }, flex_shrink: 0.0, ..Default::default() }, Kind::Box);
    }

    pub fn space_x(&mut self, width: f32) {
        self.add(Style { size: Size { width: length(width), height: auto() }, flex_shrink: 0.0, ..Default::default() }, Kind::Box);
    }

    pub fn filler(&mut self) {
        self.add(grow(Style::default()), Kind::Box);
    }

    pub fn style_last(&mut self, f: impl FnOnce(&mut Style)) {
        if let Some(node) = self.nodes.last_mut() {
            f(&mut node.style);
        }
    }

    pub fn prev_rect(&self, key: Id) -> Option<egui::Rect> {
        self.prev.get(key).map(|placed| super::egui_rect(placed.rect.translate(self.origin.x, self.origin.y)))
    }

    fn shown_rect(&self, key: Id) -> egui::Rect {
        self.prev.shown(key).map_or(egui::Rect::from_min_size(self.origin, Vec2::ZERO), |rect| super::egui_rect(rect.translate(self.origin.x, self.origin.y)))
    }

    fn surface(&mut self) -> &mut egui::Ui {
        match self.groups.last_mut() {
            Some(group) => group,
            None => self.ui,
        }
    }

    fn put_clipped(&mut self, slot: Id, widget: impl egui::Widget) -> Response {
        let shown = self.shown_rect(slot);
        let full = self.prev_rect(slot).unwrap_or(shown);
        let surface = self.surface();
        let clip = shown.intersect(surface.clip_rect());
        let mut clipped = surface.new_child(egui::UiBuilder::new().max_rect(full));
        clipped.set_clip_rect(if clip.is_positive() { clip } else { egui::Rect::NOTHING });
        clipped.put(full, widget)
    }

    pub fn interact(&mut self, id: Id, sense: Sense) -> Response {
        let rect = self.shown_rect(id);
        let response = self.surface().interact(rect, id, sense);
        self.reveal(&response);
        response
    }

    pub fn named<R>(&mut self, id: Id, role: egui::accesskit::Role, label: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        let child = self.surface().new_child(egui::UiBuilder::new().id_salt(id));
        child.ctx().accesskit_node_builder(child.unique_id(), |node| {
            node.set_role(role);
            node.set_label(label);
        });
        self.groups.push(child);
        let inner = f(self);
        self.groups.pop();
        inner
    }

    pub fn slot<R>(&mut self, id: Id, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let ctx = self.ctx();
        let size_key = id.with("slot size");
        let held = ctx.data(|data| data.get_temp::<Vec2>(size_key)).unwrap_or(Vec2::ZERO);
        let key = id.with("slot");
        self.put(key, Style { size: Size { width: auto(), height: length(held.y) }, min_size: Size { width: length(held.x), height: auto() }, flex_shrink: 0.0, ..Default::default() }, Kind::Box);
        let at = self.prev_rect(key).unwrap_or_else(|| egui::Rect::from_min_size(self.origin, Vec2::new(self.prev.size.0.max(held.x), held.y)));
        let room = egui::Rect::from_min_size(at.min, Vec2::new(at.width(), f32::INFINITY));
        let shown = self.prev.shown(key).map(|rect| super::egui_rect(rect.translate(self.origin.x, self.origin.y)));
        let surface = self.surface();
        let clip = shown.map_or(surface.clip_rect(), |shown| shown.intersect(surface.clip_rect()));
        let mut child = surface.new_child(egui::UiBuilder::new().id_salt(id).max_rect(room).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(if clip.is_positive() { clip } else { egui::Rect::NOTHING });
        let inner = f(&mut child);
        let used = child.min_rect().size();
        if (used - held).length() >= 1.0 {
            ctx.data_mut(|data| data.insert_temp(size_key, used));
            ctx.request_repaint();
        }
        inner
    }

    pub fn marker(&mut self, top: f32, height: f32, role: ColourRole) {
        self.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: length(top), bottom: auto() }, size: Size { width: auto(), height: length(height) }, ..Default::default() }, Kind::Fill { role, radius: 0.0, opacity: 1.0 });
    }

    pub fn slider(&mut self, id: Id, value: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, width: f32, label: &str) -> Response {
        let c = self.kit.c;
        let (lo, hi) = (*range.start(), *range.end());
        let span = (hi - lo).max(f64::EPSILON);
        let thumb = c.slider_thumb_size;
        let before = *value;
        let (mut response, ()) = self.hit(id, Look::Slider, Sense::click_and_drag(), fixed(width, c.switch_height), |m, response| {
            let snap = |v: f64| (lo + ((v - lo) / step).round() * step).clamp(lo, hi);
            if (response.dragged() || response.clicked())
                && let Some(at) = response.interact_pointer_pos()
            {
                let rect = response.rect;
                let fraction = f64::from(((at.x - rect.left() - f32::midpoint(thumb, 0.0)) / (rect.width() - thumb).max(1.0)).clamp(0.0, 1.0));
                *value = snap(lo + fraction * span);
                response.request_focus();
            }
            if response.has_focus() {
                response.ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
                let keys = response.ctx.input(|input| (input.key_pressed(egui::Key::ArrowLeft) || input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::ArrowRight) || input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::Home), input.key_pressed(egui::Key::End)));
                match keys {
                    (true, ..) => *value = snap(*value - step),
                    (_, true, ..) => *value = snap(*value + step),
                    (.., true, _) => *value = lo,
                    (.., true) => *value = hi,
                    _ => {}
                }
            }
            if let Some(stepped) = crate::access::stepped(m.surface(), response.id) {
                *value = snap(*value + f64::from(stepped) * step);
            }
            let at = ((*value - lo) / span) as f32;
            m.add(fixed(width, c.switch_height), Kind::Thumb { at });
        });
        if (*value - before).abs() > f64::EPSILON {
            response.mark_changed();
        }
        let shown = *value;
        response.widget_info(|| WidgetInfo::slider(true, shown, label));
        response
    }

    fn reveal(&mut self, response: &Response) {
        if !response.gained_focus() || !kit_ui::keyboard_led(&response.ctx) {
            return;
        }
        let (Some(scroll), Some(placed)) = (self.scrolls.last().copied(), self.prev.get(response.id)) else { return };
        let Some(view) = self.prev.scroll(scroll) else { return };
        let rect = placed.rect;
        let offset = if rect.y0 < view.view.y0 {
            view.offset - (view.view.y0 - rect.y0)
        } else if rect.y1 > view.view.y1 {
            view.offset + (rect.y1 - view.view.y1)
        } else {
            return;
        };
        set_offset(&self.ctx(), scroll, offset.max(0.0));
        self.ctx().request_repaint();
    }

    pub fn dimmed<R>(&mut self, on: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        let step = u32::from(on);
        self.quiet += step;
        let inner = f(self);
        self.quiet -= step;
        inner
    }

    pub fn hit<R>(&mut self, id: Id, look: Look, sense: Sense, style: Style, f: impl FnOnce(&mut Self, &Response) -> R) -> (Response, R) {
        let sense = if self.quiet > 0 { Sense::hover() } else { sense };
        let at = self.put(id, style, Kind::Hit { id, look, live: Live::default() });
        let response = self.interact(id, sense);
        let live = Live {
            hovered: response.hovered(),
            pressed: response.is_pointer_button_down_on(),
            focused: response.has_focus() && kit_ui::keyboard_led(&response.ctx),
            lit: false,
            dim: !sense.senses_click() && !sense.senses_drag(),
        };
        if let Kind::Hit { live: held, .. } = &mut self.nodes[at].kind {
            *held = live;
        }
        self.in_hit += 1;
        let inner = self.inside(at, |m| f(m, &response));
        self.in_hit -= 1;
        (response, inner)
    }

    fn speak(&mut self, at: usize, text: &str) {
        if self.in_hit > 0 || text.is_empty() {
            return;
        }
        let key = self.nodes[at].key;
        let rect = self.shown_rect(key);
        let response = self.surface().interact(rect, key, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    }

    pub fn light(&mut self, id: Id, lit: bool) {
        if let Some(Node { kind: Kind::Hit { live, .. }, .. }) = self.nodes.iter_mut().rev().find(|node| node.key == id) {
            live.lit |= lit;
        }
    }

    pub fn text(&mut self, text: &str, role: TypeRole, ink: ColourRole) {
        let at = self.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: text.to_owned(), role, ink, lines: Lines::One, dim: self.quiet > 0 });
        self.speak(at, text);
    }

    pub fn label(&mut self, text: &str, role: TypeRole, ink: ColourRole, dim: bool) {
        let at = self.add(Style { flex_grow: 1.0, flex_shrink: 1.0, min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }, Kind::Text { text: text.to_owned(), role, ink, lines: Lines::One, dim: dim || self.quiet > 0 });
        self.speak(at, text);
    }

    pub fn wrapped(&mut self, text: &str, role: TypeRole, ink: ColourRole) {
        let at = self.add(Style { flex_shrink: 1.0, min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }, Kind::Text { text: text.to_owned(), role, ink, lines: Lines::Wrap(usize::MAX), dim: self.quiet > 0 });
        self.speak(at, text);
    }

    pub fn said(&mut self, text: &str, role: TypeRole, ink: ColourRole, access: egui::accesskit::Role) {
        let at = self.add(Style { flex_shrink: 1.0, min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }, Kind::Text { text: text.to_owned(), role, ink, lines: Lines::Wrap(usize::MAX), dim: false });
        self.speak(at, text);
        let key = self.nodes[at].key;
        self.ctx().accesskit_node_builder(key, |node| node.set_role(access));
    }

    pub fn fading(&mut self, text: &str, role: TypeRole, ink: ColourRole, opacity: f32) {
        let at = self.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Fading { text: text.to_owned(), role, ink, opacity });
        if opacity >= 1.0 {
            self.speak(at, text);
        }
    }

    pub fn crossfade(&mut self, key: Id, text: &str, role: TypeRole, ink: ColourRole) {
        let ctx = self.ctx();
        let (changed, before) = super::since(&ctx, key, &text.to_owned());
        let shown = if before.is_some() { super::eased(&ctx, &self.kit, self.kit.tokens.motion.digit, changed) } else { 1.0 };
        self.boxed(Style { flex_shrink: 0.0, ..row(0.0) }, |m| {
            m.fading(text, role, ink, shown);
            if let (Some(was), true) = (before, shown < 1.0) {
                m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: auto(), top: length(0.0), bottom: auto() }, flex_shrink: 0.0, ..Default::default() }, Kind::Fading { text: was, role, ink, opacity: 1.0 - shown });
            }
        });
    }

    pub fn mono(&mut self, text: &str, ink: ColourRole, wrap: bool) {
        let at = self.add(Style { min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }, Kind::Mono { text: text.to_owned(), ink, wrap });
        self.speak(at, text);
    }

    pub fn icon(&mut self, icon: Icon, size: f32, ink: ColourRole, dim: bool) {
        let dim = dim || self.quiet > 0;
        self.add(fixed(size, size), Kind::Icon { icon, ink, dim });
    }

    pub fn art(&mut self, art: Art, w: f32, h: f32, radius: f32) {
        self.add(fixed(w, h), Kind::Art { art, radius });
    }

    pub fn width(&self, text: &str, role: TypeRole) -> f32 {
        super::measure(self.ui.ctx()).width(text, &self.kit.tokens.type_scale.get(role)).ceil()
    }

    pub fn overlay<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.boxed(Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..Default::default() }, f)
    }

    pub fn span(&mut self, from: f32, to: f32, height: f32, role: ColourRole, round: bool) {
        self.add(Style { position: Position::Absolute, ..Default::default() }, Kind::Span { from, to, height, role, round });
    }

    pub fn text_at(&mut self, text: &str, role: TypeRole, ink: ColourRole, left: f32) {
        self.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(left), right: auto(), top: length(0.0), bottom: length(0.0) }, ..Default::default() }, Kind::Text { text: text.to_owned(), role, ink, lines: Lines::One, dim: false });
    }

    pub fn swatch(&mut self, colour: scene_marks::Color, size: f32, radius: f32) {
        self.add(fixed(size, size), Kind::Swatch { colour, radius });
    }

    pub fn rule(&mut self) {
        let c = &self.kit.c;
        let (stroke, pad, inset) = (self.kit.hairline(), c.menu_separator_pad_y, c.menu_separator_inset_x);
        self.add(
            Style { size: Size { width: auto(), height: length(stroke) }, margin: taffy::Rect { left: length(inset), right: length(inset), top: length(pad), bottom: length(pad) }, flex_shrink: 0.0, ..Default::default() },
            Kind::Rule,
        );
    }

    pub fn separator(&mut self) {
        self.rule();
    }

    pub fn group(&mut self, text: &str) {
        let c = &self.kit.c;
        let (role, ink) = (c.group_font, c.group_ink);
        self.text(text, role, ink);
    }

    pub fn auto_id(&mut self) -> Id {
        self.next_key()
    }

    pub fn caption(&mut self, text: &str) {
        let c = self.kit.c;
        let style = Style { padding: taffy::Rect { left: length(c.menu_row_pad_x), right: length(c.menu_row_pad_x), top: length(c.menu_separator_pad_y), bottom: length(c.menu_item_gap) }, ..row(0.0) };
        self.boxed(style, |m| m.group(text));
    }

    pub fn heading_text(&mut self, text: &str) {
        let c = &self.kit.c;
        let (role, ink) = (c.heading_font, c.overlay_ink);
        self.text(text, role, ink);
    }

    pub fn note(&mut self, text: &str) {
        let ink = self.kit.c.overlay_quiet_ink;
        self.wrapped(text, TypeRole::Label, ink);
    }

    pub fn scroll<R>(&mut self, id: Id, max_height: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        let style = Style { max_size: Size { width: auto(), height: length(max_height) }, overflow: taffy::Point { x: taffy::Overflow::Visible, y: taffy::Overflow::Scroll }, scrollbar_width: 0.0, flex_shrink: 1.0, display: Display::Flex, flex_direction: FlexDirection::Column, ..Default::default() };
        let at = self.put(id, style, Kind::Scroll { id });
        self.scrolls.push(id);
        let inner = self.inside(at, |m| m.column(0.0, f));
        self.scrolls.pop();
        inner
    }

    pub fn scroll_across<R>(&mut self, id: Id, max_height: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        let style = Style { max_size: Size { width: auto(), height: length(max_height) }, overflow: taffy::Point { x: taffy::Overflow::Scroll, y: taffy::Overflow::Scroll }, scrollbar_width: 0.0, flex_shrink: 1.0, display: Display::Flex, flex_direction: FlexDirection::Column, align_items: AlignItems::FLEX_START, ..Default::default() };
        let at = self.put(id, style, Kind::Scroll { id });
        self.scrolls.push(id);
        let inner = self.inside(at, |m| m.boxed(Style { flex_shrink: 0.0, ..column(0.0) }, f));
        self.scrolls.pop();
        inner
    }

    pub fn list(&mut self, id: Id, count: usize, row_height: f32, max_height: f32, mut each: impl FnMut(&mut Self, usize)) {
        let view = max_height.min(count as f32 * row_height);
        let offset = offset_of(&self.ctx(), id).clamp(0.0, (count as f32 * row_height - view).max(0.0));
        let first = ((offset / row_height).floor() as usize).min(count);
        let last = (((offset + view) / row_height).ceil() as usize + 1).min(count);
        let style = Style { size: Size { width: auto(), height: length(view) }, overflow: taffy::Point { x: taffy::Overflow::Visible, y: taffy::Overflow::Scroll }, scrollbar_width: 0.0, flex_shrink: 0.0, display: Display::Flex, flex_direction: FlexDirection::Column, ..Default::default() };
        let at = self.put(id, style, Kind::Scroll { id });
        self.scrolls.push(id);
        let content = Style { padding: taffy::Rect { left: length(0.0), right: length(0.0), top: length(first as f32 * row_height), bottom: length((count - last) as f32 * row_height) }, ..column(0.0) };
        self.inside(at, |m| {
            m.boxed(content, |m| {
                for index in first..last {
                    each(m, index);
                }
            });
        });
        self.scrolls.pop();
    }

    pub fn item(&mut self, item: &MenuItem<'_>) -> Response {
        let id = self.next_key();
        self.item_as(id, item)
    }

    pub fn item_as(&mut self, id: Id, item: &MenuItem<'_>) -> Response {
        let c = self.kit.c;
        let sense = if item.disabled { Sense::hover() } else { Sense::click() };
        let (shown, held) = match item.hint.filter(|hint| !hint.is_empty()) {
            Some(why) if item.disabled => (None, Some(why)),
            hint => (hint, None),
        };
        let style = Style { min_size: Size { width: auto(), height: length(c.menu_row_min_height) }, padding: pad(c.menu_row_pad_x, c.menu_row_pad_y), ..row(c.menu_row_gap) };
        let (response, ()) = self.hit(id, Look::Row { checked: item.checked, danger: item.danger }, sense, style, |m, _| {
            let ink = if item.danger { c.negative_ink } else { c.overlay_quiet_ink };
            match item.icon {
                Some(icon) => m.icon(icon, c.menu_icon_size, ink, item.disabled),
                None if item.reserve_icon_slot => {
                    m.add(fixed(c.menu_icon_size, c.menu_icon_size), Kind::Box);
                }
                None => {}
            }
            let title = if item.danger { c.negative_ink } else { c.row_ink };
            m.label(item.label, TypeRole::Body, title, item.disabled);
            if let Some(hint) = shown {
                m.text(hint, TypeRole::Label, c.overlay_quiet_ink);
            }
            if item.checked {
                m.icon(Icon::Check, c.menu_icon_size, c.primary_band, false);
            } else if item.checkable {
                m.add(fixed(c.menu_icon_size, c.menu_icon_size), Kind::Box);
            }
        });
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(WidgetType::Button, !item.disabled, item.label);
            info.selected = item.checked.then_some(true);
            info
        });
        if let Some(hint) = shown {
            self.ctx().accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(hint));
        }
        match held {
            Some(why) => {
                self.ctx().accesskit_node_builder(response.id, |node| node.set_description(why));
                kit_ui::on_hover_tooltip(response, &self.kit, why, false)
            }
            None => response,
        }
    }

    pub fn choice(&mut self, id: Id, label: &str, checked: bool) -> Response {
        self.item_as(id, &MenuItem::new(label).checked(checked).reserve_icon_slot(false))
    }

    pub fn button(&mut self, kind: ButtonKind, size: ButtonSize, label: &str) -> Response {
        self.button_with(kind, size, None, label)
    }

    pub fn button_with(&mut self, kind: ButtonKind, size: ButtonSize, icon: Option<Icon>, label: &str) -> Response {
        let id = self.next_key();
        self.button_as(id, kind, size, icon, label, true)
    }

    pub fn button_as(&mut self, id: Id, kind: ButtonKind, size: ButtonSize, icon: Option<Icon>, label: &str, enabled: bool) -> Response {
        let c = self.kit.c;
        let (height, pad_x, glyph) = match size {
            ButtonSize::Regular => (c.button_height, c.button_pad_x, c.nav_action_glyph_size),
            ButtonSize::Small => (c.button_small_height, c.button_small_pad_x, c.popover_small_icon_size),
        };
        let ink = match kind {
            ButtonKind::Primary => c.primary_ink,
            ButtonKind::Secondary => c.button_ink,
            ButtonKind::Quiet => c.quiet_ink,
            ButtonKind::Danger => c.danger_ink,
        };
        let style = centred(Style { size: Size { width: auto(), height: length(height) }, min_size: Size { width: length(height), height: auto() }, padding: pad(pad_x, 0.0), ..row(c.edit_button_gap) });
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (response, ()) = self.hit(id, Look::Button(kind), sense, style, |m, _| {
            if let Some(icon) = icon {
                m.icon(icon, glyph, ink, !enabled);
            }
            m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: label.to_owned(), role: c.button_font, ink, lines: Lines::One, dim: !enabled });
        });
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
        response
    }

    pub fn ghost(&mut self, id: Id, icon: Icon, label: &str, danger: bool, size: f32, glyph: f32) -> Response {
        let c = self.kit.c;
        let (response, ()) = self.hit(id, Look::Ghost { danger }, Sense::click(), centred(fixed(size, size)), |m, response| {
            let active = response.hovered() || response.has_focus();
            let ink = match (danger, active) {
                (true, true) => c.negative_ink,
                (false, true) => c.overlay_ink,
                _ => c.overlay_quiet_ink,
            };
            m.icon(icon, glyph, ink, false);
        });
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        kit_ui::on_hover_tooltip(response, &self.kit, label, false)
    }

    pub fn heading(&mut self, title: &str, actions: PopoverHeadingActions<'_>) -> PopoverHeadingOutcome {
        let c = self.kit.c;
        let mut out = PopoverHeadingOutcome::default();
        let base = self.next_key();
        self.boxed(Style { size: Size { width: auto(), height: length(c.popover_heading_height) }, margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: length(c.popover_gap) }, padding: taffy::Rect { left: length(c.menu_row_pad_x), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..row(c.menu_item_gap) }, |m| {
            m.label(title, c.heading_font, c.overlay_ink, false);
            if let Some(reset) = actions.reset {
                let style = centred(Style { size: Size { width: auto(), height: length(c.popover_reset_height) }, padding: pad(c.popover_reset_pad_x, 0.0), ..row(c.popover_reset_gap) });
                let (response, ()) = m.hit(base.with("reset"), Look::Ghost { danger: false }, Sense::click(), style, |m, response| {
                    let ink = if response.hovered() || response.has_focus() { c.overlay_ink } else { c.overlay_quiet_ink };
                    m.icon(Icon::Refresh, c.popover_small_icon_size, ink, false);
                    m.text(crate::arrange::RESET, TypeRole::Ui, ink);
                });
                response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, reset));
                out.reset = kit_ui::on_hover_tooltip(response, &m.kit, reset, false).clicked();
            }
            if let Some(delete) = actions.delete {
                let response = m.ghost(base.with("delete"), Icon::Trash, delete, true, c.popover_action_size, c.menu_icon_size);
                let wanted = Id::new(kit_ui::FOCUS_DELETE);
                if response.ctx.data(|data| data.get_temp::<bool>(wanted)).unwrap_or(false) {
                    if response.has_focus() {
                        response.ctx.data_mut(|data| data.remove::<bool>(wanted));
                    } else {
                        response.request_focus();
                    }
                }
                out.delete = response.clicked();
            }
            out.close = m.ghost(base.with("close"), Icon::Close, actions.close, false, c.popover_action_size, c.menu_icon_size).clicked();
        });
        out
    }

    pub fn switch(&mut self, id: Id, on: &mut bool, label: &str) -> Response {
        let c = self.kit.c;
        let was = *on;
        let (mut response, ()) = self.hit(id, Look::Bare, Sense::click(), fixed(c.switch_width, c.switch_height), |m, response| {
            let live = Live { hovered: response.hovered(), pressed: response.is_pointer_button_down_on(), focused: response.has_focus() && kit_ui::keyboard_led(&response.ctx), lit: false, dim: false };
            m.add(fixed(c.switch_width, c.switch_height), Kind::Switch { on: was ^ response.clicked(), live });
        });
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        let now = *on;
        response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, now, label));
        response
    }

    pub fn switch_held(&mut self, id: Id, label: &str) -> Response {
        let c = self.kit.c;
        let (response, ()) = self.hit(id, Look::Bare, Sense::hover(), fixed(c.switch_width, c.switch_height), |m, _| {
            m.add(fixed(c.switch_width, c.switch_height), Kind::Switch { on: false, live: Live { dim: true, ..Live::default() } });
        });
        response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, false, false, label));
        response
    }

    pub fn switch_row(&mut self, id: Id, on: &mut bool, label: &str) -> Response {
        let c = self.kit.c;
        let style = Style { min_size: Size { width: auto(), height: length(c.row_height) }, padding: pad(c.menu_row_pad_x, 0.0), ..row(c.menu_row_gap) };
        self.boxed(style, |m| {
            m.label(label, TypeRole::Body, c.row_ink, false);
            m.switch(id, on, label)
        })
    }

    pub fn field(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, icon: Option<Icon>) -> Response {
        self.field_with(id, text, name, placeholder, FieldExtras { icon, unit: None, refused: false })
    }

    pub fn field_with(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, extras: FieldExtras<'_>) -> Response {
        let FieldExtras { icon, unit, refused } = extras;
        let c = self.kit.c;
        let hit = id.with("field");
        let style = Style { size: Size { width: auto(), height: length(c.field_height) }, min_size: Size { width: length(0.0), height: auto() }, padding: pad(c.field_pad_x, 0.0), flex_grow: 1.0, flex_shrink: 1.0, ..row(c.menu_row_gap) };
        let at = self.put(hit, style, Kind::Hit { id: hit, look: if refused { Look::Refused } else { Look::Field }, live: Live::default() });
        let font = self.kit.font(c.field_font);
        let ink = self.kit.ink(c.overlay_ink);
        let slot = id.with("slot");
        let width = self.prev_rect(slot).map_or(0.0, |rect| rect.width());
        let edit = egui::TextEdit::singleline(text).id(id).frame(egui::Frame::NONE).font(font).text_color(ink).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(width.max(0.0)).interactive(self.quiet == 0);
        let response = self.put_clipped(slot, edit);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
        self.reveal(&response);
        if let Kind::Hit { live, .. } = &mut self.nodes[at].kind {
            *live = Live { hovered: response.hovered(), pressed: false, focused: response.has_focus(), lit: false, dim: false };
        }
        let empty = text.is_empty();
        self.inside(at, |m| {
            if let Some(icon) = icon {
                m.icon(icon, c.picker_icon_size, c.overlay_quiet_ink, false);
            }
            let leaf = m.put(slot, grow(Style { size: Size { width: auto(), height: length(c.field_height) }, ..Default::default() }), Kind::Field { placeholder: placeholder.to_owned(), empty });
            m.inside(leaf, |_| {});
            if refused {
                m.icon(Icon::Alert, c.picker_icon_size, c.negative_ink, false);
            }
            if let Some(unit) = unit {
                m.text(unit, c.speed_unit_font, c.overlay_quiet_ink);
            }
        });
        response
    }

    pub fn search(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, hint: &str) -> Search {
        let c = self.kit.c;
        let hit = id.with("search");
        let holding = !text.is_empty();
        let style = Style { size: Size { width: auto(), height: length(c.catalogue_search_height) }, min_size: Size { width: length(0.0), height: auto() }, padding: pad(c.catalogue_search_pad_x, 0.0), flex_shrink: 0.0, ..row(c.catalogue_search_gap) };
        let at = self.put(hit, style, Kind::Hit { id: hit, look: Look::Search { holding }, live: Live::default() });
        let band = self.interact(hit, Sense::click());
        let slot = id.with("slot");
        let width = self.prev_rect(slot).map_or(0.0, |rect| rect.width());
        let edit = egui::TextEdit::singleline(text).id(id).frame(egui::Frame::NONE).font(self.kit.font(c.field_font)).text_color(self.kit.ink(c.overlay_ink)).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(width.max(0.0));
        let field = self.put_clipped(slot, edit);
        field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
        if band.clicked() {
            field.request_focus();
        }
        let keyboard = kit_ui::keyboard_led(&field.ctx);
        if let Kind::Hit { live, .. } = &mut self.nodes[at].kind {
            *live = Live { hovered: band.hovered() || field.hovered(), pressed: band.is_pointer_button_down_on(), focused: field.has_focus() && keyboard, lit: false, dim: false };
        }
        let empty = text.is_empty();
        let mut cleared = false;
        self.in_hit += 1;
        self.inside(at, |m| {
            m.icon(Icon::Search, c.catalogue_search_icon_size, c.overlay_quiet_ink, false);
            let leaf = m.put(slot, grow(Style { size: Size { width: auto(), height: length(c.catalogue_search_height) }, ..Default::default() }), Kind::Field { placeholder: placeholder.to_owned(), empty });
            m.inside(leaf, |_| {});
            if holding {
                let size = c.catalogue_clear_size;
                let (clear, ()) = m.hit(id.with("clear"), Look::Bare, Sense::click(), centred(fixed(size, size)), |m, response| {
                    let ink = if response.hovered() { c.overlay_ink } else { c.overlay_quiet_ink };
                    let at = m.add(Style { size: sq(size, size), ..centred(row(0.0)) }, Kind::Shape { fill: Some(c.row_selected_band), line: None, radius: f32::midpoint(size, 0.0), corners: scene_marks::Corners::ROUND });
                    m.inside(at, |m| m.icon(Icon::Close, c.catalogue_clear_glyph_size, ink, false));
                });
                clear.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, CLEAR_SEARCH));
                cleared = clear.clicked();
            } else if !hint.is_empty() {
                let at = m.add(Style { size: Size { width: auto(), height: length(c.catalogue_kbd_height) }, padding: pad(c.catalogue_kbd_pad_x, 0.0), ..centred(row(0.0)) }, Kind::Shape { fill: None, line: Some(c.control_line), radius: m.kit.tokens.radius.get(scene_style::RadiusRole::Mark), corners: scene_marks::Corners::ROUND });
                m.inside(at, |m| m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: hint.to_owned(), role: TypeRole::Micro, ink: c.overlay_quiet_ink, lines: Lines::One, dim: false }));
            }
        });
        self.in_hit -= 1;
        self.reveal(&field);
        if cleared {
            text.clear();
            field.request_focus();
        }
        Search { field, cleared }
    }

    pub fn segments(&mut self, id: Id, labels: &[&str], tips: &[&str], selected: Option<usize>, full: bool) -> Option<usize> {
        self.segment_track(id, labels, tips, (selected, full, false), &[])
    }

    pub fn segments_held(&mut self, id: Id, labels: &[&str], tips: &[&str], selected: Option<usize>, full: bool, held: &[usize]) -> Option<usize> {
        self.segment_track(id, labels, tips, (selected, full, false), held)
    }

    pub fn segments_sliding(&mut self, id: Id, labels: &[&str], selected: usize, full: bool) -> Option<usize> {
        self.segment_track(id, labels, &[], (Some(selected), full, true), &[])
    }

    fn slider_place(&self, track: Id, segment: Id) -> Option<(f32, f32, f32, f32)> {
        let (track, at) = (self.prev_rect(track)?, self.prev_rect(segment)?);
        Some((at.left() - track.left(), at.top() - track.top(), at.width(), at.height()))
    }

    fn segment_track(&mut self, id: Id, labels: &[&str], tips: &[&str], (selected, full, slide): (Option<usize>, bool, bool), held: &[usize]) -> Option<usize> {
        let c = self.kit.c;
        let mut chosen = None;
        let track = Style { padding: pad(c.tab_track_pad, c.tab_track_pad), ..row(c.tab_gap) };
        let track = if full { Style { align_self: Some(AlignSelf::STRETCH), ..track } } else { Style { align_self: Some(AlignSelf::FLEX_START), ..track } };
        let track_key = id.with("track");
        let radius = self.kit.tokens.radius.get(c.chip_radius);
        let at = self.keyed(track_key, track, Kind::Fill { role: c.tab_track_band, radius, opacity: 1.0 });
        let slid = slide.then(|| selected.and_then(|to| {
            let ctx = self.ctx();
            let (changed, before) = super::since(&ctx, id.with("slide"), &to);
            let target = self.slider_place(track_key, id.with(to))?;
            let from = before.and_then(|was| self.slider_place(track_key, id.with(was))).unwrap_or(target);
            let t = if before.is_some() { super::eased(&ctx, &self.kit, self.kit.tokens.motion.settle, changed) } else { 1.0 };
            let mix = |a: f32, b: f32| a + (b - a) * t;
            Some((mix(from.0, target.0), mix(from.1, target.1), mix(from.2, target.2), mix(from.3, target.3)))
        })).flatten();
        self.inside(at, |m| {
            if let Some((x, y, w, h)) = slid {
                m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(x), right: auto(), top: length(y), bottom: auto() }, size: Size { width: length(w), height: length(h) }, ..Default::default() }, Kind::Fill { role: c.tab_selected_band, radius, opacity: 1.0 });
            }
            for (index, label) in labels.iter().enumerate() {
                let on = selected == Some(index);
                let open = !held.contains(&index);
                let base = centred(Style { size: Size { width: auto(), height: length(c.tab_height) }, padding: pad(c.tab_pad_x, 0.0), ..row(0.0) });
                let style = if full { grow(base) } else { base };
                let (response, ()) = m.hit(id.with(index), Look::Segment { selected: on && slid.is_none() }, Sense::click(), style, |m, _| {
                    let ink = if on { c.tab_selected_ink } else { c.tab_ink };
                    m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: (*label).to_owned(), role: c.tab_font, ink, lines: Lines::One, dim: !open });
                });
                response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(WidgetType::Button, open, *label);
                    info.selected = on.then_some(true);
                    info
                });
                let response = match tips.get(index).filter(|tip| !tip.is_empty()) {
                    Some(tip) => kit_ui::on_hover_tooltip(response, &m.kit, tip, false),
                    None => response,
                };
                if response.clicked() && open {
                    chosen = Some(index);
                }
            }
        });
        chosen
    }

    pub fn row_choice(&mut self, id: Id, selected: bool, label: &str) -> Response {
        let c = self.kit.c;
        let style = Style { min_size: Size { width: auto(), height: length(c.row_height) }, padding: pad(c.row_pad_x, 0.0), ..row(c.menu_row_gap) };
        let (response, ()) = self.hit(id, Look::Row { checked: selected, danger: false }, Sense::click(), style, |m, _| {
            m.label(label, c.button_font, c.row_ink, false);
        });
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(WidgetType::Button, true, label);
            info.selected = Some(selected);
            info
        });
        response
    }

    pub fn notice(&mut self, tone: kit_ui::Severity, text: &str, action: Option<&str>) -> bool {
        let c = self.kit.c;
        let (band, ink) = match tone {
            kit_ui::Severity::Warning => (c.notice_band, c.notice_ink),
            kit_ui::Severity::Error => (c.error_band, c.error_ink),
        };
        let radius = self.kit.tokens.radius.get(c.control_radius);
        let at = self.add(Style { padding: pad(c.notice_pad_x, c.notice_pad_y), align_items: AlignItems::FLEX_START, ..row(c.notice_gap) }, Kind::Fill { role: band, radius, opacity: c.notice_opacity });
        self.inside(at, |m| {
            m.icon(Icon::Alert, c.menu_icon_size, ink, false);
            m.boxed(grow(column(c.popover_compact_pad)), |m| {
                m.said(text, TypeRole::Body, ink, egui::accesskit::Role::Alert);
                action.is_some_and(|action| m.boxed(Style { align_self: Some(AlignSelf::FLEX_START), ..row(0.0) }, |m| m.button(ButtonKind::Secondary, ButtonSize::Small, action).clicked()))
            })
        })
    }

    pub fn notice_row(&mut self, id: Id, tone: kit_ui::Severity, text: &str, action: Option<&str>, dismissible: bool) -> Option<NoticePress> {
        let c = self.kit.c;
        let ink = match tone {
            kit_ui::Severity::Warning => c.warning_mark,
            kit_ui::Severity::Error => c.negative_ink,
        };
        let mut pressed = None;
        self.boxed(Style { padding: pad(c.menu_row_pad_x, c.menu_row_pad_y), align_items: AlignItems::FLEX_START, ..row(c.menu_row_gap) }, |m| {
            m.icon(Icon::Alert, c.menu_icon_size, ink, false);
            m.boxed(grow(column(c.menu_item_gap)), |m| {
                m.said(text, TypeRole::Body, c.overlay_ink, egui::accesskit::Role::Alert);
                if let Some(action) = action {
                    m.boxed(Style { align_self: Some(AlignSelf::FLEX_START), ..row(0.0) }, |m| {
                        if m.button_as(id.with("action"), ButtonKind::Secondary, ButtonSize::Small, None, action, true).clicked() {
                            pressed = Some(NoticePress::Action);
                        }
                    });
                }
            });
            if dismissible && m.ghost(id.with("dismiss"), Icon::Close, crate::chrome::DISMISS, false, c.popover_action_size, c.menu_icon_size).clicked() {
                pressed = Some(NoticePress::Dismiss);
            }
        });
        pressed
    }

    pub fn status(&mut self, id: Id, shown: &kit_ui::Status<'_>) -> Option<kit_ui::Press> {
        match self.status_row(id, shown, false) {
            Some(StatusPress::Press(press)) => Some(press),
            Some(StatusPress::Dismiss) | None => None,
        }
    }

    pub fn status_row(&mut self, id: Id, shown: &kit_ui::Status<'_>, dismissible: bool) -> Option<StatusPress> {
        use kit_ui::{Press, StatusTone};
        let c = self.kit.c;
        let mark = match shown.tone {
            StatusTone::Error => Some(c.negative_ink),
            StatusTone::Warning => Some(c.warning_mark),
            StatusTone::Busy | StatusTone::Quiet => None,
        };
        let mut pressed = None;
        self.boxed(Style { padding: pad(c.menu_row_pad_x, c.menu_row_pad_y), align_items: AlignItems::FLEX_START, ..row(c.menu_row_gap) }, |m| {
            if let Some(ink) = mark {
                m.icon(Icon::Alert, c.menu_icon_size, ink, false);
            }
            m.boxed(grow(column(c.menu_item_gap)), |m| {
                let sense = if shown.reason.is_some() { Sense::hover() | Sense::focusable_noninteractive() } else { Sense::hover() };
                let (title, ()) = m.hit(id.with("title"), Look::Bare, sense, Style { align_items: AlignItems::BASELINE, ..row(c.menu_row_gap) }, |m, _| {
                    m.text(shown.title, TypeRole::BodyStrong, c.overlay_ink);
                    if let Some(quantity) = shown.quantity {
                        m.text(quantity, TypeRole::Label, c.overlay_quiet_ink);
                    }
                });
                let spoken = shown.spoken();
                title.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, spoken.as_str()));
                let alert = shown.tone == StatusTone::Error;
                m.ctx().accesskit_node_builder(title.id, |node| {
                    node.set_role(if alert { egui::accesskit::Role::Alert } else { egui::accesskit::Role::Status });
                    node.set_label(spoken.as_str());
                    if let Some(reason) = shown.reason {
                        node.set_description(reason);
                    }
                });
                if let Some(reason) = shown.reason {
                    kit_ui::reason_tip(title, &m.kit, reason);
                }
                if shown.action.is_some() || shown.details.is_some() {
                    m.boxed(Style { align_self: Some(AlignSelf::FLEX_START), ..row(c.button_gap) }, |m| {
                        if let Some(action) = shown.action
                            && m.button_as(id.with("action"), ButtonKind::Secondary, ButtonSize::Small, None, action, true).clicked()
                        {
                            pressed = Some(StatusPress::Press(Press::Action));
                        }
                        if shown.details.is_some() && m.button_as(id.with("details"), ButtonKind::Quiet, ButtonSize::Small, None, chrome_controls::status::DETAILS, true).clicked() {
                            pressed = Some(StatusPress::Press(Press::Details));
                        }
                    });
                }
            });
            if dismissible && m.ghost(id.with("dismiss"), Icon::Close, crate::chrome::DISMISS, false, c.popover_action_size, c.menu_icon_size).clicked() {
                pressed = Some(StatusPress::Dismiss);
            }
        });
        pressed
    }

    pub fn accent_note(&mut self, icon: Icon, text: &str) {
        let c = self.kit.c;
        let radius = self.kit.tokens.radius.get(c.control_radius);
        let at = self.add(Style { padding: pad(c.settings_row_pad_x, c.settings_row_pad_y), ..row(c.notice_gap) }, Kind::Plate { fill: Some((c.placeholder_band, 1.0)), line: Some((c.guide_line, c.edit_line_opacity)), width: c.control_stroke, radius });
        self.inside(at, |m| {
            m.icon(icon, c.menu_icon_size, c.guide_line, false);
            m.boxed(grow(column(0.0)), |m| m.wrapped(text, TypeRole::Body, c.overlay_ink));
        });
    }

    pub fn reveal_key(&mut self, key: Id) -> bool {
        let Some(scroll) = self.scrolls.last().copied() else { return true };
        let (Some(placed), Some(view)) = (self.prev.get(key), self.prev.scroll(scroll)) else { return false };
        let rect = placed.rect;
        let centred = view.offset + f32::midpoint(rect.y0 + rect.y1, 0.0) - f32::midpoint(view.view.y0 + view.view.y1, 0.0);
        set_offset(&self.ctx(), scroll, centred.clamp(0.0, (view.content - view.view.height()).max(0.0)));
        self.ctx().request_repaint();
        true
    }

    pub fn select<T: PartialEq + Clone>(&mut self, id: Id, label: &str, current: &T, options: &[(T, String)], width: f32) -> Option<T> {
        self.select_marked(id, label, current, options, width, &Marks::default())
    }

    pub fn select_marked<T: PartialEq + Clone>(&mut self, id: Id, label: &str, current: &T, options: &[(T, String)], width: f32, marks: &Marks<'_>) -> Option<T> {
        let c = self.kit.c;
        let shown = options.iter().find(|(value, _)| value == current).map_or("", |(_, name)| name.as_str());
        let trigger_id = id.with("trigger");
        let style = Style { size: Size { width: length(width), height: length(c.button_small_height) }, padding: pad(c.button_small_pad_x, 0.0), ..row(c.edit_button_gap) };
        let (trigger, ()) = self.hit(trigger_id, Look::Button(ButtonKind::Secondary), Sense::click(), style, |m, _| {
            m.label(shown, c.button_font, c.button_ink, false);
            m.icon(Icon::ChevronDown, c.popover_small_icon_size, c.button_ink, false);
        });
        trigger.widget_info(|| {
            let mut info = WidgetInfo::labeled(WidgetType::ComboBox, true, label);
            info.current_text_value = Some(shown.to_owned());
            info
        });
        let ctx = self.ctx();
        if trigger.clicked() {
            kit_ui::popover_toggle(&ctx, id, Some(trigger.id));
        }
        if !kit_ui::popover_is_open(&ctx, id) {
            return None;
        }
        let mut chosen = None;
        let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).min_width(trigger.rect.width().max(c.widget_menu_min_width)).max_height(c.picker_height).opener(kit_ui::popover_opener(&ctx, id));
        let out = super::popover(&ctx, &self.kit, config, |m| {
            let query_id = id.with("find");
            let mut query = ctx.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
            if let Some(name) = marks.find {
                let field = m.field(query_id.with("field"), &mut query, name, name, Some(Icon::Search));
                m.scope.autofocus(&field);
                ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
                m.space(c.menu_item_gap);
            }
            let wanted = query.trim().to_lowercase();
            let mut ids = Vec::new();
            for (at, (value, name)) in options.iter().enumerate() {
                if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
                    continue;
                }
                let warn = marks.warn.iter().find(|(held, _)| *held == at).map(|(_, why)| *why);
                let response = m.option_row(id.with(("option", at)), name, value == current, warn);
                if value == current {
                    m.scope.autofocus(&response);
                }
                ids.push(response.id);
                if response.clicked() {
                    if value != current {
                        chosen = Some(value.clone());
                    }
                    m.scope.close();
                }
                if wanted.is_empty() && marks.rules.contains(&at) {
                    m.rule();
                }
            }
            kit_ui::menu_keys(&m.ctx(), &ids);
        });
        if out.closed {
            ctx.data_mut(|data| data.remove::<String>(id.with("find")));
            kit_ui::popover_close(&ctx, id, true);
        }
        chosen
    }

    fn option_row(&mut self, id: Id, label: &str, checked: bool, warn: Option<&str>) -> Response {
        let c = self.kit.c;
        let style = Style { min_size: Size { width: auto(), height: length(c.menu_row_min_height) }, padding: pad(c.menu_row_pad_x, c.menu_row_pad_y), ..row(c.menu_row_gap) };
        let (response, ()) = self.hit(id, Look::Row { checked: false, danger: false }, Sense::click(), style, |m, _| {
            m.label(label, TypeRole::Body, c.row_ink, false);
            if warn.is_some() {
                let dot = c.calendar_dot_size;
                m.add(centred(fixed(dot, dot)), Kind::Shape { fill: Some(c.warning_ink), line: None, radius: f32::midpoint(dot, 0.0), corners: scene_marks::Corners::ROUND });
            }
            if checked {
                m.icon(Icon::Check, c.menu_icon_size, c.primary_band, false);
            } else {
                m.add(fixed(c.menu_icon_size, c.menu_icon_size), Kind::Box);
            }
        });
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(WidgetType::Button, true, label);
            info.selected = checked.then_some(true);
            info
        });
        match warn {
            Some(why) => {
                self.ctx().accesskit_node_builder(response.id, |node| node.set_description(why));
                kit_ui::on_hover_tooltip(response, &self.kit, why, false)
            }
            None => response,
        }
    }

    pub fn prev_scroll(&self, id: Id) -> Option<(f32, f32, f32)> {
        self.prev.scroll(id).map(|scrolled| (scrolled.offset, scrolled.content, scrolled.view.height()))
    }

    pub fn buttons<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let c = self.kit.c;
        self.boxed(Style { justify_content: JustifyContent::FLEX_END, flex_wrap: FlexWrap::Wrap, gap: Size { width: length(c.button_gap), height: length(c.button_gap) }, margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(c.popover_compact_pad), bottom: length(0.0) }, ..row(c.button_gap) }, f)
    }

    pub fn confirm(&mut self, confirmation: Confirmation<'_>, just_entered: bool) -> ConfirmChoice {
        let c = self.kit.c;
        let base = self.next_key();
        let mut choice = ConfirmChoice::Pending;
        self.boxed(Style { size: Size { width: length(c.confirm_width), height: auto() }, ..column(c.popover_compact_pad) }, |m| {
            m.wrapped(confirmation.title, TypeRole::BodyStrong, c.overlay_ink);
            if !confirmation.detail.is_empty() {
                m.wrapped(confirmation.detail, TypeRole::Label, c.overlay_quiet_ink);
            }
            m.boxed(Style { justify_content: JustifyContent::FLEX_END, margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(c.popover_compact_pad), bottom: length(0.0) }, ..row(c.popover_gap) }, |m| {
                let cancel = m.button_as(base.with("cancel"), ButtonKind::Quiet, ButtonSize::Small, None, crate::arrange::CANCEL, true);
                if just_entered {
                    cancel.request_focus();
                } else {
                    m.scope.autofocus(&cancel);
                }
                if cancel.clicked() {
                    choice = ConfirmChoice::Cancel;
                }
                if m.button_as(base.with("confirm"), ButtonKind::Danger, ButtonSize::Small, None, confirmation.action, true).clicked() {
                    choice = ConfirmChoice::Confirm;
                }
            });
        });
        choice
    }
}

fn offset_key(id: Id) -> Id {
    id.with("menu scroll offset")
}

pub fn offset_of(ctx: &egui::Context, id: Id) -> f32 {
    ctx.data(|data| data.get_temp::<f32>(offset_key(id))).unwrap_or(0.0)
}

pub fn set_offset(ctx: &egui::Context, id: Id, offset: f32) {
    ctx.data_mut(|data| data.insert_temp(offset_key(id), offset));
}
