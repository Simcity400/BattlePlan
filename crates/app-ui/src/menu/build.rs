use std::sync::Arc;

use egui::{Id, Response, Sense, Vec2, WidgetInfo, WidgetType};
use scene_style::{ColourRole, TypeRole};
use taffy::prelude::*;
use widget_core::art::Art;

use super::{Kind, Laid, Lines, Live, Look, Node};
use crate::components::{self as kit_ui, ConfirmChoice, Confirmation, Kind as ButtonKind, Kit, PopoverScope, Size as ButtonSize};
use crate::icons::Icon;

pub use super::controls::{CLEAR_SEARCH, Flip, Height, Search, Steps};
pub(crate) use super::controls::{FieldExtras, RowState, Segments};

#[derive(Clone, Copy, Debug, Default)]
pub struct Marks<'a> {
    pub rules: &'a [usize],
    pub warn: &'a [(usize, &'a str)],
    pub held: &'a [(usize, &'a str)],
    pub find: Option<&'a str>,
    pub shown: Option<&'a str>,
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

pub(crate) fn sq(w: f32, h: f32) -> Size<Dimension> {
    Size { width: length(w), height: length(h) }
}

pub fn pad(x: f32, y: f32) -> taffy::Rect<LengthPercentage> {
    taffy::Rect { left: length(x), right: length(x), top: length(y), bottom: length(y) }
}

pub(crate) fn sq_gap(gap: f32) -> Size<LengthPercentage> {
    Size { width: length(gap), height: length(gap) }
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

    pub fn finish(mut self) -> (Vec<Node>, PopoverScope) {
        self.scope.settle();
        super::controls::feedback(self.ui, &self.kit, &mut self.nodes, &self.prev);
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

    pub(crate) fn keyed_box<R>(&mut self, key: Id, style: Style, f: impl FnOnce(&mut Self) -> R) -> R {
        let at = self.put(key, style, Kind::Box);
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

    pub(crate) fn space_x(&mut self, width: f32) {
        self.add(Style { size: Size { width: length(width), height: auto() }, flex_shrink: 0.0, ..Default::default() }, Kind::Box);
    }

    pub fn filler(&mut self) {
        self.add(grow(Style::default()), Kind::Box);
    }

    pub(super) fn prev_kind(&self, key: Id) -> Option<&Kind> {
        self.prev.get(key).map(|placed| &placed.kind)
    }

    pub(crate) fn prev_rect(&self, key: Id) -> Option<egui::Rect> {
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

    pub(super) fn put_clipped(&mut self, slot: Id, widget: impl egui::Widget) -> Response {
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
        self.scope.offer(&response);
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

    pub(super) fn is_quiet(&self) -> bool {
        self.quiet > 0
    }

    pub(super) fn set_live(&mut self, at: usize, live: Live) {
        if let Kind::Hit { live: held, .. } = &mut self.nodes[at].kind {
            *held = live;
        }
    }

    pub(super) fn hold_speech<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.in_hit += 1;
        let inner = f(self);
        self.in_hit -= 1;
        inner
    }

    pub(super) fn reveal(&mut self, response: &Response) {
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
        let live = Live::from_response(&response, !sense.senses_click() && !sense.senses_drag());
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
        if response.layer_id.order != egui::Order::Tooltip && response.hovered() && self.clipped_label(&self.nodes[at]).is_some() {
            kit_ui::on_hover_tooltip(response, &self.kit, text, true);
        }
    }

    fn clipped_label<'a>(&self, node: &'a Node) -> Option<&'a str> {
        let Kind::Text { text, role, lines: Lines::One, .. } = &node.kind else { return None };
        let placed = self.prev.get(node.key)?;
        (self.width(text, *role) > placed.rect.width().ceil()).then_some(text.as_str())
    }

    pub(crate) fn reveal_label(&self, response: Response) -> Response {
        if response.layer_id.order != egui::Order::Tooltip
            && (response.hovered() || response.has_focus())
            && let Some(text) = self.nodes.iter().rev().take_while(|node| node.key != response.id).find_map(|node| self.clipped_label(node))
        {
            return kit_ui::reason_tip(response, &self.kit, text);
        }
        response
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
        self.lines(text, role, ink, usize::MAX);
    }

    pub fn lines(&mut self, text: &str, role: TypeRole, ink: ColourRole, most: usize) {
        self.multiline(text, role, ink, Lines::Wrap(most));
    }

    pub fn multiline(&mut self, text: &str, role: TypeRole, ink: ColourRole, lines: Lines) {
        let at = self.add(Style { flex_shrink: 1.0, min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }, Kind::Text { text: text.to_owned(), role, ink, lines, dim: self.quiet > 0 });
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
        let shown = if before.is_some() { super::eased(&ctx, &self.kit, self.kit.tokens.motion.control, changed) } else { 1.0 };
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

    pub fn ring(&mut self, size: f32, left: f32, role: ColourRole) {
        self.add(fixed(size, size), Kind::Ring { left, role });
    }

    pub fn art(&mut self, art: Art, w: f32, h: f32, radius: f32) {
        self.add(fixed(w, h), Kind::Art { art, radius });
    }

    pub fn inline_art(&mut self, art: Art, w: f32, h: f32) {
        self.add(fixed(w, h), Kind::InlineArt(art));
    }

    pub fn flag(&mut self, art: Art, w: f32, h: f32) {
        let radius = widget_core::flag::radius(&self.kit.c);
        self.art(art, w, h, radius);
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

    pub fn rule(&mut self) {
        let c = &self.kit.c;
        let (stroke, pad, inset) = (self.kit.hairline(), c.menu_separator_pad_y, c.menu_separator_inset_x);
        self.add(
            Style { size: Size { width: auto(), height: length(stroke) }, margin: taffy::Rect { left: length(inset), right: length(inset), top: length(pad), bottom: length(pad) }, flex_shrink: 0.0, ..Default::default() },
            Kind::Rule,
        );
    }

    pub fn separator(&mut self) {
        if self.nodes.last().is_some_and(|node| node.parent == self.stack.last().copied() && matches!(node.kind, Kind::Rule)) {
            return;
        }
        self.rule();
    }

    pub fn group(&mut self, text: &str) {
        let c = &self.kit.c;
        let (role, ink) = (c.group_font, c.group_ink);
        self.text(text, role, ink);
    }

    pub(crate) fn auto_id(&mut self) -> Id {
        self.next_key()
    }

    pub fn caption(&mut self, text: &str) {
        let c = self.kit.c;
        let style = Style { padding: taffy::Rect { left: length(self.kit.menu.pad_x), right: length(self.kit.menu.pad_x), top: length(c.menu_separator_pad_y), bottom: length(c.menu_item_gap) }, ..row(0.0) };
        self.boxed(style, |m| m.group(text));
    }

    pub(crate) fn heading_text(&mut self, text: &str) {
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

    pub(crate) fn scroll_across<R>(&mut self, id: Id, max_height: f32, f: impl FnOnce(&mut Self) -> R) -> R {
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
        let rail = if count as f32 * row_height > view { self.kit.frame.rail_width + self.kit.frame.rail_gap } else { 0.0 };
        let content = Style { padding: taffy::Rect { left: length(0.0), right: length(rail), top: length(first as f32 * row_height), bottom: length((count - last) as f32 * row_height) }, ..column(0.0) };
        self.inside(at, |m| {
            m.boxed(content, |m| {
                for index in first..last {
                    each(m, index);
                }
            });
        });
        self.scrolls.pop();
    }

    pub fn notice(&mut self, tone: kit_ui::Severity, text: &str, action: Option<&str>) -> bool {
        let spacing = self.kit.menu;
        let c = self.kit.c;
        let (band, ink) = match tone {
            kit_ui::Severity::Warning => (c.notice_band, c.notice_ink),
            kit_ui::Severity::Error => (c.error_band, c.error_ink),
        };
        let radius = self.kit.tokens.radius.get(c.control_radius);
        let at = self.add(Style { padding: pad(c.notice_pad_x, c.notice_pad_y), align_items: AlignItems::FLEX_START, ..row(c.notice_gap) }, Kind::Fill { role: band, radius, opacity: c.notice_opacity });
        self.inside(at, |m| {
            m.icon(Icon::Alert, spacing.icon, ink, false);
            m.boxed(grow(column(spacing.compact_pad)), |m| {
                m.said(text, TypeRole::Body, ink, egui::accesskit::Role::Alert);
                action.is_some_and(|action| m.boxed(Style { align_self: Some(AlignSelf::FLEX_START), ..row(0.0) }, |m| m.button(ButtonKind::Secondary, ButtonSize::Small, action).clicked()))
            })
        })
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
        let spacing = self.kit.menu;
        let busy = shown.tone == StatusTone::Busy;
        let align_items = if busy { AlignItems::CENTER } else { AlignItems::FLEX_START };
        self.boxed(Style { padding: pad(spacing.pad_x, spacing.pad_y), align_items, ..row(spacing.gap) }, |m| {
            if let Some(ink) = mark {
                m.icon(Icon::Alert, spacing.icon, ink, false);
            } else if busy {
                m.add(fixed(c.menu_icon_size, c.menu_icon_size), Kind::Spinner { reduced: m.kit.reduced });
                if !m.kit.reduced {
                    m.ctx().request_repaint();
                }
            }
            m.boxed(grow(column(c.menu_item_gap)), |m| {
                let sense = if shown.reason.is_some() { Sense::hover() | Sense::focusable_noninteractive() } else { Sense::hover() };
                let (title, ()) = m.hit(id.with("title"), Look::Bare, sense, Style { align_items: AlignItems::BASELINE, ..row(spacing.gap) }, |m, _| {
                    m.label(shown.title, TypeRole::BodyStrong, c.overlay_ink, false);
                    if let Some(quantity) = shown.quantity {
                        m.text(quantity, TypeRole::Label, c.overlay_quiet_ink);
                    }
                });
                let spoken = shown.spoken();
                title.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, spoken.as_str()));
                m.ctx().accesskit_node_builder(title.id, |node| {
                    node.set_role(match shown.tone {
                        StatusTone::Error => egui::accesskit::Role::Alert,
                        StatusTone::Busy => egui::accesskit::Role::ProgressIndicator,
                        StatusTone::Warning | StatusTone::Quiet => egui::accesskit::Role::Status,
                    });
                    node.set_label(spoken.as_str());
                    if let Some(reason) = shown.reason {
                        node.set_description(reason);
                    }
                });
                match chrome_controls::status::reason_on_face(shown) {
                    Some(reason) => m.wrapped(reason, TypeRole::Label, c.overlay_quiet_ink),
                    None => {
                        if let Some(reason) = shown.reason {
                            kit_ui::reason_tip(title, &m.kit, reason);
                        }
                    }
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
            if dismissible && m.icon_button(id.with("dismiss"), Icon::Close, crate::chrome::DISMISS, false, chrome_controls::Availability::Open).clicked() {
                pressed = Some(StatusPress::Dismiss);
            }
        });
        pressed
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

    pub(crate) fn reveal_top(&mut self, key: Id) -> bool {
        let Some(scroll) = self.scrolls.last().copied() else { return true };
        let (Some(placed), Some(view)) = (self.prev.get(key), self.prev.scroll(scroll)) else { return false };
        let top = view.offset + placed.rect.y0 - view.view.y0;
        set_offset(&self.ctx(), scroll, top.clamp(0.0, (view.content - view.view.height()).max(0.0)));
        self.ctx().request_repaint();
        true
    }

    pub(crate) fn prev_scroll(&self, id: Id) -> Option<(f32, f32, f32)> {
        self.prev.scroll(id).map(|scrolled| (scrolled.offset, scrolled.content, scrolled.view.height()))
    }

    pub fn buttons<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let c = self.kit.c;
        self.boxed(Style { justify_content: JustifyContent::FLEX_END, flex_wrap: FlexWrap::Wrap, gap: Size { width: length(c.button_gap), height: length(c.button_gap) }, margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(self.kit.menu.compact_pad), bottom: length(0.0) }, ..row(c.button_gap) }, f)
    }

    pub fn confirm(&mut self, confirmation: Confirmation<'_>, just_entered: bool) -> ConfirmChoice {
        let spacing = self.kit.menu;
        let c = self.kit.c;
        let base = self.next_key();
        let mut choice = ConfirmChoice::Pending;
        self.boxed(Style { size: Size { width: length(c.confirm_width), height: auto() }, ..column(spacing.compact_pad) }, |m| {
            m.wrapped(confirmation.title, TypeRole::BodyStrong, c.overlay_ink);
            m.boxed(Style { justify_content: JustifyContent::FLEX_END, margin: taffy::Rect { left: length(0.0), right: length(0.0), top: length(spacing.compact_pad), bottom: length(0.0) }, ..row(c.popover_gap) }, |m| {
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
    ctx.data(|data| data.get_temp::<widget_core::list::SmoothScroll>(offset_key(id))).map_or(0.0, |s| s.current)
}

pub(crate) fn target_offset_of(ctx: &egui::Context, id: Id) -> f32 {
    ctx.data(|data| data.get_temp::<widget_core::list::SmoothScroll>(offset_key(id))).map_or(0.0, |s| s.target)
}

pub(crate) fn set_offset(ctx: &egui::Context, id: Id, offset: f32) {
    ctx.data_mut(|data| data.insert_temp(offset_key(id), widget_core::list::SmoothScroll::new(offset)));
}

pub(crate) fn add_smooth_offset(ctx: &egui::Context, id: Id, delta: f32, max: f32) {
    ctx.data_mut(|data| {
        let mut s = data.get_temp::<widget_core::list::SmoothScroll>(offset_key(id)).unwrap_or_default();
        s.add_smooth(delta, max);
        data.insert_temp(offset_key(id), s);
    });
}

pub(crate) fn add_direct_offset(ctx: &egui::Context, id: Id, delta: f32, max: f32) {
    ctx.data_mut(|data| {
        let mut s = data.get_temp::<widget_core::list::SmoothScroll>(offset_key(id)).unwrap_or_default();
        s.add_direct(delta, max);
        data.insert_temp(offset_key(id), s);
    });
}

pub(crate) fn is_moving(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|data| data.get_temp::<widget_core::list::SmoothScroll>(offset_key(id))).is_some_and(|s| s.moving())
}

pub(crate) fn tick_offset(ctx: &egui::Context, id: Id, dt: f32, max: f32, reduced: bool, eps: f32) -> bool {
    ctx.data_mut(|data| {
        let Some(mut s) = data.get_temp::<widget_core::list::SmoothScroll>(offset_key(id)) else { return false };
        let moved = s.tick(dt, max, reduced, eps);
        let moving = s.moving();
        data.insert_temp(offset_key(id), s);
        moved || moving
    })
}
