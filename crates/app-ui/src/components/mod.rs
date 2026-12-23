pub mod calendar;
mod card;
pub mod picker;

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, RadiusRole, Tokens, TypeRole};
use widget_core::{TipRow, Tone, Tooltip};

use crate::icons::{self, Icon};

pub use app_base::chrome_host::{CardPlace, pixels};

#[derive(Clone, Debug)]
pub struct Kit {
    pub c: ChromeStyle,
    pub tokens: Tokens,
    pub bar: f32,
    pub reduced: bool,
    pub frame: scene_style::FrameStyle,
    pub density: Density,
    pub menu: metrics::Menu,
}

pub use chrome_controls::{Availability, Density, Kind, Size, Toggle};
use chrome_controls::metrics;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceLevel {
    Overlay,
    Window,
    Tooltip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverAlign {
    Start,
    Centre,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorRect {
    pub rect: egui::Rect,
    pub aside: Option<f32>,
}

impl AnchorRect {
    pub fn of(rect: egui::Rect) -> Self {
        Self { rect, aside: None }
    }

    pub fn at(point: egui::Pos2) -> Self {
        Self { rect: egui::Rect::from_min_size(point, Vec2::ZERO), aside: None }
    }

    pub fn with_aside(mut self, aside: f32) -> Self {
        self.aside = Some(aside);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Escape,
    OutsideClick,
    Programmatic,
    TabbedAway,
}

#[derive(Clone, Debug)]
pub struct PopoverConfig<'a> {
    pub id: egui::Id,
    pub anchor: AnchorRect,
    pub anchor_origin: egui::Pos2,
    pub align: PopoverAlign,
    pub width: Option<f32>,
    pub min_width: Option<f32>,
    pub max_height: Option<f32>,
    pub padding: Option<Vec2>,
    pub opener: Option<egui::Id>,
    pub label: &'a str,
    pub level: SurfaceLevel,
    pub order: egui::Order,
}

impl<'a> PopoverConfig<'a> {
    pub fn new(id: egui::Id, anchor: AnchorRect, label: &'a str) -> Self {
        Self {
            id,
            anchor,
            anchor_origin: anchor.rect.min,
            align: PopoverAlign::End,
            width: None,
            min_width: None,
            max_height: None,
            padding: None,
            opener: None,
            label,
            level: SurfaceLevel::Overlay,
            order: egui::Order::Foreground,
        }
    }

    pub fn align(mut self, align: PopoverAlign) -> Self {
        self.align = align;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = Some(min_width);
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self
    }

    pub fn padding(mut self, padding: Vec2) -> Self {
        self.padding = Some(padding);
        self
    }

    pub fn opener(mut self, opener: Option<egui::Id>) -> Self {
        self.opener = opener;
        self
    }

    pub fn level(mut self, level: SurfaceLevel) -> Self {
        self.level = level;
        self
    }

    pub fn order(mut self, order: egui::Order) -> Self {
        self.order = order;
        self
    }
}

pub struct PopoverScope {
    pub just_opened: bool,
    pub expand_in_place: bool,
    keyboard: bool,
    autofocused: bool,
    offered: Vec<Response>,
    pub escape_consumed: bool,
    pub close_requested: bool,
    pub keep_open: bool,
}

impl PopoverScope {
    pub fn opened(just_opened: bool, keyboard: bool) -> Self {
        Self { just_opened, expand_in_place: false, keyboard, autofocused: false, offered: Vec::new(), escape_consumed: false, close_requested: false, keep_open: false }
    }

    pub(crate) fn autofocus(&mut self, response: &Response) {
        let typed = egui::text_edit::TextEditState::load(&response.ctx, response.id).is_some();
        if self.just_opened && !self.autofocused && (self.keyboard || typed) {
            chrome_controls::focus::focus_quietly(response);
            self.autofocused = true;
        }
    }

    pub fn offer(&mut self, response: &Response) {
        if self.just_opened && self.keyboard && response.sense.is_focusable() {
            self.offered.push(response.clone());
        }
    }

    pub fn settle(&mut self) {
        let offered = std::mem::take(&mut self.offered);
        let Some(first) = offered.first().filter(|_| !self.autofocused) else { return };
        let focused = first.ctx.memory(|memory| memory.focused()).and_then(|id| first.ctx.read_response(id));
        if focused.is_none_or(|held| held.layer_id != first.layer_id) {
            chrome_controls::focus::focus_quietly(first);
            self.autofocused = true;
        }
    }

    pub(crate) fn consume_escape(&mut self) {
        self.escape_consumed = true;
    }

    pub fn child<R>(&mut self, ctx: &egui::Context, child: &PopoverResponse<R>) {
        if ctx.input(|input| input.pointer.interact_pos().is_some_and(|at| child.rect.contains(at))) {
            self.keep_open();
        }
        if child.close_reason == Some(CloseReason::Escape) {
            self.consume_escape();
        }
    }

    pub fn keep_open(&mut self) {
        self.keep_open = true;
    }

    pub fn close(&mut self) {
        self.close_requested = true;
    }
}

pub struct PopoverResponse<R> {
    pub inner: R,
    pub rect: egui::Rect,
    pub closed: bool,
    pub close_reason: Option<CloseReason>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PopoverHeadingActions<'a> {
    pub export: Option<&'a str>,
    pub add: Option<&'a str>,
    pub reset: Option<&'a str>,
    pub delete: Option<&'a str>,
    pub close: &'a str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopoverHeadingOutcome {
    pub export: bool,
    pub add: bool,
    pub reset: bool,
    pub delete: bool,
    pub close: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirmation<'a> {
    pub title: &'a str,
    pub action: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    Pending,
    Cancel,
    Confirm,
}

#[derive(Clone, Debug)]
pub struct MenuItem<'a> {
    pub flag: Option<widget_core::Art>,
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub hint: Option<&'a str>,
    pub key: Option<app_state::keys::Chord>,
    pub checked: bool,
    pub checkable: bool,
    pub danger: bool,
    pub disabled: bool,
    pub reserve_icon_slot: bool,
    pub confirm: Option<Confirmation<'a>>,
    pub ruled: bool,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            flag: None,
            hint: None,
            key: None,
            checked: false,
            checkable: false,
            danger: false,
            disabled: false,
            reserve_icon_slot: true,
            confirm: None,
            ruled: false,
        }
    }

    pub fn ruled(mut self) -> Self {
        self.ruled = true;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn key(mut self, key: Option<app_state::keys::Chord>) -> Self {
        self.key = key;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self.checkable = true;
        self
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn reserve_icon_slot(mut self, reserve: bool) -> Self {
        self.reserve_icon_slot = reserve;
        self
    }

    pub fn confirm(mut self, confirmation: Confirmation<'a>) -> Self {
        self.confirm = Some(confirmation);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContextMenuOutcome {
    pub chosen: Option<usize>,
    pub closed: bool,
}

const ACTIVE_POPOVERS_KEY: &str = "battleplan active popovers";
const OPEN_POPOVERS_KEY: &str = "battleplan open popovers";
pub(crate) const FOCUS_DELETE: &str = "battleplan focus popover delete";

#[derive(Clone, Copy, Debug)]
struct ManagedPopover {
    open: bool,
    changed_at: f64,
    opener: Option<egui::Id>,
}

pub use app_base::style::colour;

impl Kit {
    pub fn new(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Self {
        Self { c: styles.chrome, tokens: tokens.clone(), bar: styles.frame.header_height, reduced, frame: styles.frame, density: Density::Regular, menu: metrics::menu(&styles.chrome, Density::Regular) }
    }

    pub fn ink(&self, role: ColourRole) -> Color32 {
        colour(&self.tokens, role)
    }

    pub fn faded(&self, role: ColourRole, opacity: f32) -> Color32 {
        self.ink(role).gamma_multiply(opacity)
    }

    pub fn radius(&self, role: RadiusRole) -> CornerRadius {
        CornerRadius::same(self.tokens.radius.get(role).round().clamp(0.0, f32::from(u8::MAX)) as u8)
    }

    pub fn font(&self, role: TypeRole) -> FontId {
        crate::style::font_id(&self.tokens, role)
    }

    pub fn weighted(&self, text: impl Into<String>, font: TypeRole, ink: Color32) -> RichText {
        crate::style::rich_text(&self.tokens, text, font, ink)
    }

    pub fn text(&self, text: impl Into<String>, font: TypeRole, ink: ColourRole) -> RichText {
        self.weighted(text, font, self.ink(ink))
    }

    pub fn space(&self, role: scene_style::SpaceRole) -> f32 {
        self.tokens.space.get(role)
    }

    pub fn hairline(&self) -> f32 {
        self.tokens.stroke.get(scene_style::StrokeRole::Hairline)
    }

    pub fn margin(x: f32, y: f32) -> Margin {
        let at = |v: f32| v.round().clamp(0.0, f32::from(i8::MAX)) as i8;
        Margin::symmetric(at(x), at(y))
    }

    pub fn corner(radius: f32) -> CornerRadius {
        CornerRadius::same(radius.round().clamp(0.0, f32::from(u8::MAX)) as u8)
    }

    pub fn floating(&self) -> Kit {
        Kit { c: self.c.floating(), ..self.clone() }
    }

    pub fn compact(&self) -> Kit {
        Kit { density: Density::Menu, menu: metrics::menu(&self.c, Density::Menu), ..self.clone() }
    }

    pub fn field(&self) -> metrics::Control {
        metrics::field(&self.c, self.density)
    }

    pub fn button(&self, size: Size) -> metrics::Control {
        metrics::button(&self.c, self.density, size)
    }

    pub fn segment(&self) -> metrics::Segment {
        metrics::segment(&self.c, self.density)
    }

    pub fn icon_button(&self) -> metrics::IconButton {
        metrics::icon_button(&self.c, self.density)
    }

    pub fn row(&self) -> metrics::Row {
        metrics::row(&self.c, self.density)
    }

    pub fn slider(&self) -> metrics::Slider {
        metrics::slider(&self.c, self.density)
    }

    pub fn switch(&self) -> metrics::Switch {
        metrics::switch(&self.c)
    }

    pub fn menu_width<'a>(&self, ctx: &egui::Context, labels: impl IntoIterator<Item = &'a str>, icons: bool) -> f32 {
        let c = &self.c;
        let font = self.font(TypeRole::Body);
        let widest = labels.into_iter().map(|label| ctx.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), font.clone(), Color32::PLACEHOLDER).size().x)).fold(0.0, f32::max);
        let slot = self.menu.icon + self.menu.gap;
        let row = self.menu.pad_x + if icons { slot } else { 0.0 } + widest + slot + self.menu.pad_x;
        (row + self.menu.pad + self.menu.pad).ceil().max(c.widget_menu_min_width)
    }

    pub fn track(&self) -> egui::Frame {
        egui::Frame::new().fill(self.ink(self.c.tab_track_band)).stroke(Stroke::new(self.c.control_stroke, self.ink(self.c.control_line))).corner_radius(self.radius(self.c.control_radius)).inner_margin(Self::margin(self.c.tab_track_pad, self.c.tab_track_pad))
    }
}

pub use chrome_controls::focus::{keyboard_led, note_input};

pub(crate) fn popover_placement(c: &ChromeStyle, anchor: AnchorRect, size: Vec2, viewport: egui::Rect, align: PopoverAlign) -> egui::Pos2 {
    let below = anchor.rect.bottom() + c.popover_gap;
    let fits_below = below + size.y <= viewport.bottom() - c.popover_edge;
    let beside = !fits_below && anchor.aside.is_some();
    let left = if let Some(aside) = anchor.aside.filter(|_| beside) {
        aside + c.popover_gap
    } else {
        match align {
            PopoverAlign::Start => anchor.rect.left(),
            PopoverAlign::Centre => anchor.rect.center().x - f32::midpoint(size.x, 0.0),
            PopoverAlign::End => anchor.rect.right() - size.x,
        }
    };
    let top = if fits_below {
        below
    } else if beside {
        anchor.rect.top()
    } else {
        anchor.rect.top() - size.y - c.popover_gap
    };
    let min_x = viewport.left() + c.popover_edge;
    let min_y = viewport.top() + c.popover_edge;
    let max_x = (viewport.right() - size.x - c.popover_edge).max(min_x);
    let max_y = (viewport.bottom() - size.y - c.popover_edge).max(min_y);
    egui::pos2(left.clamp(min_x, max_x), top.clamp(min_y, max_y))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Popover,
    Modal,
}

#[derive(Clone, Copy, Debug)]
struct Active {
    id: egui::Id,
    seen: u64,
    overlay: Overlay,
}

pub(crate) fn record_active_popover(ctx: &egui::Context, id: egui::Id, active: bool) {
    record_active(ctx, id, active.then_some(Overlay::Popover));
}

pub fn record_active(ctx: &egui::Context, id: egui::Id, open: Option<Overlay>) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| {
        let mut list: Vec<Active> = data.get_temp(egui::Id::new(ACTIVE_POPOVERS_KEY)).unwrap_or_default();
        list.retain(|entry| entry.id != id && entry.seen.saturating_add(1) >= frame);
        if let Some(overlay) = open {
            list.push(Active { id, seen: frame, overlay });
        }
        data.insert_temp(egui::Id::new(ACTIVE_POPOVERS_KEY), list);
    });
}

fn active(ctx: &egui::Context) -> Vec<Active> {
    let frame = ctx.cumulative_frame_nr();
    let mut list: Vec<Active> = ctx.data(|data| data.get_temp(egui::Id::new(ACTIVE_POPOVERS_KEY))).unwrap_or_default();
    list.retain(|entry| entry.seen.saturating_add(1) >= frame);
    list
}

fn popover_surface(ctx: &egui::Context, layer: egui::LayerId) -> Option<egui::Rect> {
    let beside = active(ctx).iter().any(|entry| entry.id == layer.id && entry.overlay == Overlay::Popover);
    if beside { ctx.memory(|memory| memory.area_rect(layer.id)) } else { None }
}

fn managed_map(ctx: &egui::Context) -> Vec<(egui::Id, ManagedPopover)> {
    ctx.data(|data| data.get_temp(egui::Id::new(OPEN_POPOVERS_KEY)).unwrap_or_default())
}

fn set_managed(ctx: &egui::Context, id: egui::Id, next: Option<ManagedPopover>) {
    ctx.data_mut(|data| {
        let mut list: Vec<(egui::Id, ManagedPopover)> = data.get_temp(egui::Id::new(OPEN_POPOVERS_KEY)).unwrap_or_default();
        list.retain(|(entry, _)| *entry != id);
        if let Some(state) = next {
            list.push((id, state));
        }
        data.insert_temp(egui::Id::new(OPEN_POPOVERS_KEY), list);
    });
}

pub(crate) fn popover_is_open(ctx: &egui::Context, id: egui::Id) -> bool {
    managed_map(ctx).into_iter().any(|(entry, state)| entry == id && state.open)
}

pub(crate) fn popover_open(ctx: &egui::Context, id: egui::Id, opener: Option<egui::Id>) {
    let now = ctx.input(|input| input.time);
    let opener = opener.or_else(|| ctx.memory(|memory| memory.focused()));
    ctx.data_mut(|data| {
        let mut list: Vec<(egui::Id, ManagedPopover)> = data.get_temp(egui::Id::new(OPEN_POPOVERS_KEY)).unwrap_or_default();
        for (entry, state) in &mut list {
            if *entry != id && state.open {
                state.open = false;
                state.changed_at = now;
            }
        }
        list.retain(|(entry, _)| *entry != id);
        list.push((id, ManagedPopover { open: true, changed_at: now, opener }));
        data.insert_temp(egui::Id::new(OPEN_POPOVERS_KEY), list);
    });
    record_active_popover(ctx, id, true);
}

pub(crate) fn popover_close(ctx: &egui::Context, id: egui::Id, restore_focus: bool) {
    let now = ctx.input(|input| input.time);
    let existing = managed_map(ctx).into_iter().find(|(entry, _)| *entry == id).map(|(_, state)| state);
    if let Some(state) = existing {
        if restore_focus
            && keyboard_led(ctx)
            && let Some(opener) = state.opener
        {
            ctx.memory_mut(|memory| memory.request_focus(opener));
        }
        set_managed(ctx, id, Some(ManagedPopover { open: false, changed_at: now, opener: None }));
    }
    record_active_popover(ctx, id, false);
}

pub(crate) fn forget_opener(ctx: &egui::Context, id: egui::Id) {
    if let Some(state) = managed_map(ctx).into_iter().find(|(entry, _)| *entry == id).map(|(_, state)| state) {
        set_managed(ctx, id, Some(ManagedPopover { opener: None, ..state }));
    }
}

pub(crate) fn popover_toggle(ctx: &egui::Context, id: egui::Id, opener: Option<egui::Id>) -> bool {
    if popover_is_open(ctx, id) {
        popover_close(ctx, id, true);
        false
    } else {
        popover_open(ctx, id, opener);
        true
    }
}

pub(crate) fn popover_opener(ctx: &egui::Context, id: egui::Id) -> Option<egui::Id> {
    managed_map(ctx).into_iter().find(|(entry, _)| *entry == id).and_then(|(_, state)| state.opener)
}

pub fn any_popover_open(ctx: &egui::Context) -> bool {
    any_popover_except(ctx, None)
}

pub(crate) fn any_popover_except(ctx: &egui::Context, except: Option<egui::Id>) -> bool {
    active(ctx).iter().any(|entry| Some(entry.id) != except) || managed_map(ctx).into_iter().any(|(id, state)| state.open && Some(id) != except)
}

pub(crate) fn menu_keys(ctx: &egui::Context, enabled_ids: &[egui::Id]) {
    if enabled_ids.is_empty() {
        return;
    }
    let focused = ctx.memory(|memory| memory.focused());
    let current = focused.and_then(|id| enabled_ids.iter().position(|entry| *entry == id));
    if let Some(id) = focused
        && current.is_some()
    {
        ctx.memory_mut(|memory| {
            memory.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, ..Default::default() });
        });
    }
    let next = ctx.input(|input| {
        if input.key_pressed(egui::Key::ArrowDown) {
            Some(match current {
                Some(at) => (at + 1) % enabled_ids.len(),
                None => 0,
            })
        } else if input.key_pressed(egui::Key::ArrowUp) {
            Some(match current {
                Some(at) => (at + enabled_ids.len() - 1) % enabled_ids.len(),
                None => enabled_ids.len() - 1,
            })
        } else if input.key_pressed(egui::Key::Home) {
            Some(0)
        } else if input.key_pressed(egui::Key::End) {
            Some(enabled_ids.len() - 1)
        } else {
            None
        }
    });
    if let Some(at) = next {
        ctx.memory_mut(|memory| {
            memory.request_focus(enabled_ids[at]);
            memory.move_focus(egui::FocusDirection::None);
        });
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ContextConfirmState {
    confirming: Option<usize>,
    entered_this_frame: bool,
    back_to: Option<usize>,
}

pub(crate) fn context_menu(ctx: &egui::Context, kit: &Kit, id: egui::Id, anchor: AnchorRect, label: &str, items: &[MenuItem<'_>]) -> ContextMenuOutcome {
    if items.is_empty() {
        return ContextMenuOutcome { chosen: None, closed: true };
    }
    let c = &kit.c;
    let state_key = id.with("context confirm");
    let mut state = ctx.data(|data| data.get_temp::<ContextConfirmState>(state_key)).unwrap_or_default();
    let config = PopoverConfig::new(id, anchor, label).align(PopoverAlign::Start).min_width(c.widget_menu_min_width).padding(Vec2::splat(c.widget_menu_pad)).opener(popover_opener(ctx, id));
    let mut chosen = None;
    let out = crate::menu::popover(ctx, kit, config, |m| {
        if m.scope.just_opened {
            state = ContextConfirmState::default();
        }
        if let Some(at) = state.confirming
            && let Some(item) = items.get(at)
            && let Some(confirmation) = item.confirm
        {
            if m.ctx().input(|input| input.key_pressed(egui::Key::Escape)) {
                m.scope.consume_escape();
                state.confirming = None;
                state.back_to = Some(at);
                state.entered_this_frame = false;
                return;
            }
            let just_entered = std::mem::take(&mut state.entered_this_frame);
            match m.confirm(confirmation, just_entered) {
                ConfirmChoice::Pending => {}
                ConfirmChoice::Cancel => {
                    state.confirming = None;
                    state.back_to = Some(at);
                }
                ConfirmChoice::Confirm => {
                    chosen = Some(at);
                    state.confirming = None;
                    m.scope.close();
                }
            }
            return;
        }
        let mut enabled_ids = Vec::new();
        let mut first_response = None;
        let mut restore_response = None;
        for (index, item) in items.iter().enumerate() {
            if index > 0 && (item.ruled || (item.danger && !items[index - 1].danger)) {
                m.separator();
            }
            let response = m.item_as(id.with(("row", index)), item);
            if !item.disabled {
                enabled_ids.push(response.id);
                if first_response.is_none() {
                    first_response = Some(response.clone());
                }
                if state.back_to == Some(index) {
                    restore_response = Some(response.clone());
                }
            }
            if !item.disabled && response.clicked() {
                if item.confirm.is_some() {
                    state.confirming = Some(index);
                    state.entered_this_frame = true;
                } else {
                    chosen = Some(index);
                    m.scope.close();
                }
            }
        }
        if let Some(target) = restore_response {
            target.request_focus();
            state.back_to = None;
        } else if let Some(first) = first_response {
            m.scope.autofocus(&first);
        }
        menu_keys(ctx, &enabled_ids);
    });
    if out.closed {
        ctx.data_mut(|data| data.remove::<ContextConfirmState>(state_key));
    } else {
        ctx.data_mut(|data| data.insert_temp(state_key, state));
    }
    ContextMenuOutcome { chosen, closed: out.closed }
}

fn tip_left(c: &ChromeStyle, x: f32, width: f32, viewport: egui::Rect) -> f32 {
    let edge = c.text_tooltip_edge;
    x.clamp(viewport.left() + edge, (viewport.right() - width - edge).max(viewport.left() + edge))
}

fn tip_top(c: &ChromeStyle, anchor: egui::Rect, height: f32, viewport: egui::Rect, floor: f32, below_first: bool) -> f32 {
    let edge = c.text_tooltip_edge;
    let above = anchor.top() - c.popover_gap - height;
    let below = anchor.bottom() + c.popover_gap;
    match below_first {
        true if below + height <= viewport.bottom() - edge => below,
        true => above.max(floor),
        false if above >= floor => above,
        false => below.min(viewport.bottom() - edge - height).max(viewport.top() + edge),
    }
}

pub(crate) fn tooltip_origin(c: &ChromeStyle, anchor: egui::Rect, surface: Option<egui::Rect>, size: Vec2, viewport: egui::Rect) -> egui::Pos2 {
    let edge = c.text_tooltip_edge;
    if let Some(surface) = surface {
        let top = (anchor.center().y - f32::midpoint(size.y, 0.0)).clamp(viewport.top() + edge, (viewport.bottom() - size.y - edge).max(viewport.top() + edge));
        let right = surface.right() + c.popover_gap;
        if right + size.x <= viewport.right() - edge {
            return egui::pos2(right, top);
        }
        let left = surface.left() - c.popover_gap - size.x;
        if left >= viewport.left() + edge {
            return egui::pos2(left, top);
        }
    }
    let left = tip_left(c, anchor.center().x - f32::midpoint(size.x, 0.0), size.x, viewport);
    egui::pos2(left, tip_top(c, anchor, size.y, viewport, viewport.top() + edge, true))
}

pub(crate) fn text_tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, anchor: egui::Rect, compact: bool) {
    text_tooltip_in(ctx, kit, id, text, anchor, None, compact);
}

pub(crate) fn title_tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, title: egui::Rect) {
    let c = &kit.c;
    let viewport = ctx.content_rect();
    let place = |size: Vec2| egui::pos2(tip_left(c, title.left(), size.x, viewport), tip_top(c, title, size.y, viewport, viewport.top() + c.text_tooltip_edge, true));
    text_tooltip_placed(ctx, kit, id, text, false, place);
}

pub(crate) fn header_reading(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, chip: egui::Rect) {
    let c = &kit.c;
    let viewport = ctx.content_rect();
    let place = |size: Vec2| egui::pos2(tip_left(c, chip.left() - c.popover_gap - size.x, size.x, viewport), (chip.center().y - f32::midpoint(size.y, 0.0)).max(viewport.top() + c.text_tooltip_edge));
    text_tooltip_placed(ctx, kit, id, text, true, place);
}

fn text_tooltip_in(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, anchor: egui::Rect, surface: Option<egui::Rect>, compact: bool) {
    let c = &kit.c;
    let viewport = ctx.content_rect();
    text_tooltip_placed(ctx, kit, id, text, compact, |size| tooltip_origin(c, anchor, surface, size, viewport));
}

fn text_tooltip_placed(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, compact: bool, place: impl Fn(Vec2) -> egui::Pos2) {
    if text.is_empty() {
        return;
    }
    let c = &kit.c;
    let now = ctx.input(|input| input.time);
    let frame_nr = ctx.cumulative_frame_nr();
    let fade_key = id.with("tip fade");
    let previous = ctx.data(|data| data.get_temp::<(f64, u64)>(fade_key));
    let held = previous.filter(|(_, last)| last.saturating_add(1) >= frame_nr);
    let started_at = held.map_or(now, |(started, _)| started);
    ctx.data_mut(|data| data.insert_temp(fade_key, (started_at, frame_nr)));
    let fade = scene_style::Motion { duration_ms: c.text_tooltip_fade_ms, easing: kit.tokens.motion.overlay_in.easing };
    let opacity = crate::menu::eased(ctx, kit, fade, started_at);
    let viewport = ctx.content_rect();
    let max_width = c.text_tooltip_max_width.min((viewport.width() - c.text_tooltip_edge - c.text_tooltip_edge).max(c.text_tooltip_min_width));
    let pad_y = if compact { c.text_tooltip_compact_pad_y } else { c.text_tooltip_pad_y };
    let on = kit.floating();
    let shape = crate::menu::Surface { id, label: "", order: egui::Order::Tooltip, padding: Vec2::new(c.text_tooltip_pad_x, pad_y), width: None, min_width: 0.0, max_height: None, interactable: false, scrim: false, radius: Some(c.overlay_radius), material: scene_style::FloatingSurface::Hover, page: false, elevation: Some(c.tooltip_elevation), kept: None };
    let scope = PopoverScope::opened(held.is_none(), false);
    let _ = crate::menu::surface(ctx, &on, &shape, scope, opacity, place, |m| {
        let inner = (max_width - c.text_tooltip_pad_x - c.text_tooltip_pad_x).max(0.0);
        m.boxed(taffy::Style { max_size: taffy::Size { width: taffy::prelude::length(inner), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| m.wrapped(text, TypeRole::Label, on.c.overlay_ink));
    });
}

#[derive(Clone, Copy, Default)]
struct HoverSession {
    frame: u64,
    armed: bool,
    pressed: bool,
}

pub(crate) fn on_hover_tooltip(response: Response, kit: &Kit, text: &str, compact: bool) -> Response {
    on_hover_tooltip_in(response, kit, text, compact, None)
}

pub(crate) fn on_hover_tooltip_in(response: Response, kit: &Kit, text: &str, compact: bool, surface: Option<egui::Rect>) -> Response {
    let key = response.id.with("hover session");
    if !response.hovered() || response.ctx.pointer_hover_pos().is_none() {
        response.ctx.data_mut(|data| data.remove::<HoverSession>(key));
        return response;
    }
    let frame = response.ctx.cumulative_frame_nr();
    let moved = response.ctx.input(|input| input.pointer.delta() != Vec2::ZERO || input.events.iter().any(|event| matches!(event, egui::Event::PointerMoved(_))));
    let press = response.clicked() || response.is_pointer_button_down_on();
    let ready = response.ctx.data_mut(|data| {
        let hover = data.get_temp_mut_or_default::<HoverSession>(key);
        if hover.frame.saturating_add(1) < frame {
            *hover = HoverSession::default();
        }
        hover.frame = frame;
        hover.armed |= moved;
        hover.pressed |= press;
        hover.armed && !hover.pressed
    });
    let opened = managed_map(&response.ctx).into_iter().any(|(_, state)| state.open && state.opener == Some(response.id));
    if ready && !opened && !text.is_empty() {
        let surface = surface.or_else(|| popover_surface(&response.ctx, response.layer_id));
        text_tooltip_in(&response.ctx, kit, response.id.with("hover tip"), text, response.rect, surface, compact);
    }
    response
}

pub use chrome_controls::status::{DETAILS, Layout as StatusLayout, Press, Status, Tone as StatusTone};

pub(crate) fn reason_tip(response: Response, kit: &Kit, text: &str) -> Response {
    if response.has_focus() && keyboard_led(&response.ctx) {
        let surface = popover_surface(&response.ctx, response.layer_id);
        text_tooltip_in(&response.ctx, kit, response.id.with("reason tip"), text, response.rect, surface, false);
    }
    on_hover_tooltip(response, kit, text, false)
}

pub fn status(ui: &mut Ui, kit: &Kit, id: egui::Id, shown: &Status<'_>, layout: StatusLayout, wrap: bool) -> Option<Press> {
    let tip = |response: Response, text: &str| reason_tip(response, kit, text);
    let alert = |painter: &egui::Painter, rect: egui::Rect, ink: Color32| icons::paint(painter, rect, Icon::Alert, ink);
    let busy = |ui: &Ui, rect: egui::Rect| turning_arc(ui, kit, rect);
    let hooks = chrome_controls::status::Hooks { tip: &tip, reduced: kit.reduced, alert: Some(&alert), busy: Some(&busy), face: chrome_controls::status::Face::Failures, wrap };
    chrome_controls::status::status(ui, chrome_controls::status::Theme { chrome: &kit.c, frame: &kit.frame, tokens: &kit.tokens }, id, shown, layout, &hooks)
}

pub(crate) fn status_act(press: Option<Press>, shown: &Status<'_>, action: impl FnOnce() -> Option<crate::chrome::Act>) -> Option<crate::chrome::Act> {
    match press? {
        Press::Action => action(),
        Press::Details => crate::chrome::FailureDetail::of(shown).map(crate::chrome::Act::ShowDetail),
        Press::Copy => shown.details.map(|detail| crate::chrome::Act::CopyText(detail.to_owned())),
    }
}

pub fn button(ui: &mut Ui, kit: &Kit, kind: Kind, size: Size, label: &str) -> Response {
    chrome_controls::button(ui, &kit.c, &kit.tokens, kind, size, label)
}

pub(crate) fn button_with_icon(ui: &mut Ui, kit: &Kit, kind: Kind, size: Size, icon: Icon, label: &str) -> Response {
    chrome_controls::press(ui, &kit.c, &kit.tokens, kit.density, &chrome_controls::Button::new(kind, size, label).leading(icon))
}

pub fn field(ui: &mut Ui, kit: &Kit, text: &mut String, name: &str, id: egui::Id) -> Response {
    let c = &kit.c;
    let response = ui
        .scope(|ui| {
            let field = kit.field();
            ui.spacing_mut().interact_size.y = field.height;
            ui.add(
                egui::TextEdit::singleline(text)
                    .id(id)
                    .hint_text(kit.text(name, c.field_font, c.quiet_ink))
                    .font(kit.font(c.field_font))
                    .margin(Kit::margin(field.pad_x, 0.0))
                    .vertical_align(egui::Align::Center)
                    .min_size(Vec2::new(0.0, field.height))
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
    response
}

pub(crate) fn wheel_split(input: &egui::InputState, line: f32, page: f32) -> (egui::Vec2, egui::Vec2) {
    let mut smooth = egui::Vec2::ZERO;
    let mut direct = egui::Vec2::ZERO;
    for event in &input.events {
        let egui::Event::MouseWheel { unit, delta, modifiers, phase: egui::TouchPhase::Start | egui::TouchPhase::Move } = event else { continue };
        if modifiers.ctrl || modifiers.command {
            continue;
        }
        let delta = if modifiers.shift { egui::vec2(delta.x + delta.y, 0.0) } else { *delta };
        match unit {
            egui::MouseWheelUnit::Point => direct += delta,
            egui::MouseWheelUnit::Line => smooth += delta * line,
            egui::MouseWheelUnit::Page => smooth += delta * page,
        }
    }
    (smooth, direct)
}

pub(crate) fn rail_offset(response: &Response, rail: &widget_core::list::Rail, origin: egui::Pos2) -> Option<f32> {
    let at = response.interact_pointer_pos()?;
    let local = |point: egui::Pos2| scene_marks::Point::new(point.x - origin.x, point.y - origin.y);
    let (pressed, start) = response.ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.press_origin()));
    response.ctx.data_mut(|data| {
        if pressed {
            data.insert_temp(response.id, rail.grab(local(start.unwrap_or(at))));
        }
        let drag = data.get_temp::<widget_core::list::RailDrag>(response.id)?;
        if !response.is_pointer_button_down_on() {
            data.remove::<widget_core::list::RailDrag>(response.id);
        }
        Some(drag.offset(local(at)))
    })
}

#[derive(Clone, Copy, Debug)]
pub struct EmptyState<'a> {
    pub icon: Icon,
    pub title: &'a str,
    pub action: Option<(Option<Icon>, &'a str)>,
}

pub fn empty_state(ui: &mut Ui, kit: &Kit, id: egui::Id, state: EmptyState<'_>) -> bool {
    let c = &kit.c;
    let ctx = ui.ctx().clone();
    let now = ctx.input(|input| input.time);
    let frame_nr = ctx.cumulative_frame_nr();
    let rise_key = id.with("empty rise");
    let previous = ctx.data(|data| data.get_temp::<(f64, u64)>(rise_key));
    let started_at = match previous {
        Some((started, last)) if last.saturating_add(1) >= frame_nr => started,
        _ => now,
    };
    ctx.data_mut(|data| data.insert_temp(rise_key, (started_at, frame_nr)));
    let motion = scene_style::Motion { duration_ms: c.empty_rise_ms, easing: kit.tokens.motion.overlay_in.easing };
    let opacity = crate::menu::eased(&ctx, kit, motion, started_at);
    let offset_y = c.empty_rise_offset * (1.0 - opacity);
    let area = ui.max_rect();
    let card_w = (area.width() - c.page_pad_x).max(c.min_content_width).min(c.modal_width);
    let left_pad = f32::midpoint((area.width() - card_w).max(0.0), 0.0);
    let height_key = id.with("empty height");
    let prev_h = ctx.data(|data| data.get_temp::<f32>(height_key));
    let top_pad = prev_h.map_or(c.empty_page_pad_y, |h| f32::midpoint((area.height() - h).max(0.0), 0.0).max(c.empty_page_pad_y));
    let mut pressed = false;
    let mut measured = 0.0;
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        ui.multiply_opacity(opacity);
        ui.add_space(top_pad + offset_y);
        ui.horizontal_top(|ui| {
            ui.add_space(left_pad);
            let plate = chrome_controls::menu::surface_frame(c, &kit.tokens, kit.tokens.material(scene_style::GlassSurface::Panel)).inner_margin(Kit::margin(c.modal_pad_x, c.modal_pad_y));
            let inner_w = (card_w - c.modal_pad_x - c.modal_pad_x).max(c.popover_min_size);
            let card = plate.show(ui, |ui| {
                ui.set_width(inner_w);
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (tile_rect, _) = ui.allocate_exact_size(Vec2::splat(c.empty_icon_tile_size), Sense::hover());
                    ui.painter().rect(tile_rect, kit.radius(c.control_radius), kit.ink(c.button_hover_band), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
                    icons::paint(ui.painter(), egui::Rect::from_center_size(tile_rect.center(), Vec2::splat(c.empty_icon_size)), state.icon, kit.ink(c.quiet_ink));
                    ui.add_space(c.settings_row_pad_y);
                    ui.add(egui::Label::new(kit.text(state.title, c.empty_title_font, c.overlay_ink)).wrap());
                    if let Some((action_icon, action_label)) = state.action {
                        ui.add_space(c.settings_row_pad_x);
                        let response = match action_icon {
                            Some(icon) => button_with_icon(ui, kit, Kind::Primary, Size::Regular, icon, action_label),
                            None => button(ui, kit, Kind::Primary, Size::Regular, action_label),
                        };
                        pressed = response.clicked();
                    }
                });
            });
            measured = card.response.rect.height();
        });
        ui.add_space(c.empty_page_pad_y);
    });
    if prev_h.is_none_or(|was| (was - measured).abs() > 1.0) && measured > 0.0 {
        ctx.data_mut(|data| data.insert_temp(height_key, measured));
        ctx.request_repaint();
    }
    pressed
}

pub(crate) fn status_over(ctx: &egui::Context, kit: &Kit, id: egui::Id, area: egui::Rect, shown: Option<&Status<'_>>) -> Option<Press> {
    let shown = shown.filter(|_| area.is_positive())?;
    let opacity = crate::menu::host::opening(ctx, kit, id);
    let bounds = area.translate(Vec2::new(0.0, kit.c.empty_rise_offset * (1.0 - opacity)));
    crate::menu::host::notice(ctx, kit, id, bounds, egui::Align2::CENTER_CENTER, opacity, |m| m.status(id.with("status"), shown)).inner
}

fn turning_arc(ui: &Ui, kit: &Kit, rect: egui::Rect) {
    let c = &kit.c;
    let stroke = c.bar_ring_stroke;
    let centre = rect.center();
    let ring = f32::midpoint(rect.width().min(rect.height()), 0.0) - f32::midpoint(stroke, 0.0);
    ui.painter().circle_stroke(centre, ring, Stroke::new(stroke, kit.ink(c.shell_track)));
    let ink = kit.ink(c.shell_accent_tint);
    if kit.reduced {
        let steps = ring.ceil().max(1.0) as usize;
        let points: Vec<egui::Pos2> = (0..=steps).map(|at| centre + Vec2::angled(-FRAC_PI_2 + FRAC_PI_2 * at as f32 / steps as f32) * ring).collect();
        ui.painter().add(egui::Shape::line(points, Stroke::new(stroke, ink)));
    } else {
        let time = ui.input(|input| input.time);
        crate::kept::piece(
            ui,
            crate::kept::Piece::Spinner(crate::kept::SpinnerPiece {
                centre,
                ring,
                stroke,
                ink,
                turn_seconds: widget_core::pose::seconds(kit.frame.spinner_turn_ms),
            }),
            crate::kept::Now { hour: None, position: None, time },
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmptyPress {
    Primary,
    Secondary,
}

pub(crate) fn bare_empty_state(ui: &mut Ui, kit: &Kit, id: egui::Id, state: &EmptyState<'_>, hint: Option<&str>, secondary: Option<(Option<Icon>, &str)>) -> Option<EmptyPress> {
    use scene_style::SpaceRole;
    let c = &kit.c;
    let ctx = ui.ctx().clone();
    let now = ctx.input(|input| input.time);
    let frame_nr = ctx.cumulative_frame_nr();
    let rise_key = id.with("empty rise");
    let started_at = match ctx.data(|data| data.get_temp::<(f64, u64)>(rise_key)) {
        Some((started, last)) if last.saturating_add(1) >= frame_nr => started,
        _ => now,
    };
    ctx.data_mut(|data| data.insert_temp(rise_key, (started_at, frame_nr)));
    let motion = scene_style::Motion { duration_ms: c.empty_rise_ms, easing: kit.tokens.motion.overlay_in.easing };
    let opacity = crate::menu::eased(&ctx, kit, motion, started_at);
    let offset_y = c.empty_rise_offset * (1.0 - opacity);
    let area = ui.max_rect();
    let mut pressed = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(area).id_salt(id), |ui| {
        ui.multiply_opacity(opacity);
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let line = |text, role, ink| {
                egui::WidgetText::from(kit.text(text, role, ink))
                    .into_galley(ui, Some(egui::TextWrapMode::Wrap), area.width(), egui::TextStyle::Body)
            };
            let title = line(state.title, c.empty_title_font, c.overlay_ink);
            let detail = hint.map(|hint| line(hint, TypeRole::Body, c.quiet_ink));
            let title_gap = kit.space(SpaceRole::Xl);
            let detail_gap = kit.space(SpaceRole::Md);
            let action_gap = kit.space(SpaceRole::Xxl);
            let button_gap = kit.space(SpaceRole::Lg);
            let control = kit.button(Size::Regular);
            let width = |(icon, label): (Option<Icon>, &str)| {
                let glyph = icon.map_or(0.0, |_| kit.icon_button().glyph + c.edit_button_gap);
                let text = egui::WidgetText::from(kit.weighted(label, c.button_font, Color32::PLACEHOLDER))
                    .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
                (control.pad_x + glyph + text.size().x + control.pad_x).max(control.height)
            };
            let row = state.action.zip(secondary)
                .map(|(primary, other)| width(primary) + button_gap + width(other))
                .filter(|width| *width <= area.width());
            let mut height = c.empty_icon_tile_size + title_gap + title.size().y;
            if let Some(detail) = &detail {
                height += detail_gap + detail.size().y;
            }
            if state.action.is_some() {
                height += action_gap + control.height;
            }
            if secondary.is_some() && row.is_none() {
                height += button_gap + control.height;
            }
            let top = f32::midpoint((area.height() - height).max(0.0), 0.0);
            ui.add_space(top + offset_y);
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(c.empty_icon_tile_size), Sense::hover());
            ui.painter().rect_filled(tile, kit.radius(c.overlay_radius), kit.ink(c.row_selected_band));
            icons::paint(ui.painter(), egui::Rect::from_center_size(tile.center(), Vec2::splat(c.empty_icon_size)), state.icon, kit.ink(c.shell_tint_ink));
            ui.add_space(title_gap);
            ui.add(egui::Label::new(title));
            if let Some(detail) = detail {
                ui.add_space(detail_gap);
                ui.add(egui::Label::new(detail));
            }
            let button = |ui: &mut Ui, kind: Kind, (icon, label): (Option<Icon>, &str)| match icon {
                Some(icon) => button_with_icon(ui, kit, kind, Size::Regular, icon, label),
                None => button(ui, kit, kind, Size::Regular, label),
            };
            if let (Some(row), Some(primary), Some(other)) = (row, state.action, secondary) {
                ui.add_space(action_gap);
                ui.allocate_ui_with_layout(Vec2::new(row, control.height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = button_gap;
                    if button(ui, Kind::Primary, primary).clicked() {
                        pressed = Some(EmptyPress::Primary);
                    }
                    if button(ui, Kind::Secondary, other).clicked() {
                        pressed = Some(EmptyPress::Secondary);
                    }
                });
            } else {
                if let Some(action) = state.action {
                    ui.add_space(action_gap);
                    if button(ui, Kind::Primary, action).clicked() {
                        pressed = Some(EmptyPress::Primary);
                    }
                }
                if let Some(action) = secondary {
                    ui.add_space(button_gap);
                    if button(ui, Kind::Secondary, action).clicked() {
                        pressed = Some(EmptyPress::Secondary);
                    }
                }
            }
        });
    });
    pressed
}

fn tone_ink(c: &ChromeStyle, tone: Tone) -> ColourRole {
    match tone {
        Tone::Default => c.overlay_ink,
        Tone::Accent => c.tooltip_accent_ink,
        Tone::Warning => c.warning_ink,
        Tone::Positive => c.positive_ink,
        Tone::Negative => c.negative_ink,
        Tone::Muted => c.overlay_quiet_ink,
    }
}

fn hovered_column(c: &ChromeStyle, pointer: Option<egui::Pos2>, anchor: egui::Rect, within: egui::Rect) -> Option<egui::Pos2> {
    pointer.filter(|p| {
        c.tooltip_align == scene_style::ChromeTooltipAlign::Cursor
            && anchor.height() > anchor.width()
            && within.contains(*p)
            && anchor.y_range().contains(p.y)
    })
}

fn beside_widget(c: &ChromeStyle, anchor: egui::Rect, within: egui::Rect, size: Vec2, viewport: egui::Rect) -> Option<egui::Pos2> {
    let room = viewport.shrink(c.text_tooltip_edge);
    let top = anchor.top().clamp(room.top(), (room.bottom() - size.y).max(room.top()));
    let after = within.right() + c.popover_gap;
    let before = within.left() - c.popover_gap - size.x;
    if after + size.x <= room.right() {
        Some(egui::pos2(after, top))
    } else if before >= room.left() {
        Some(egui::pos2(before, top))
    } else {
        None
    }
}

pub(crate) fn card_origin(c: &ChromeStyle, pointer: Option<egui::Pos2>, anchor: egui::Rect, within: egui::Rect, band: f32, size: Vec2, viewport: egui::Rect, beside: bool) -> egui::Pos2 {
    use scene_style::ChromeTooltipAlign;
    let edge = c.text_tooltip_edge;
    let header = anchor.top() < (within.top() + band).min(within.bottom());
    if beside
        && !header
        && let Some(origin) = beside_widget(c, anchor, within, size, viewport)
    {
        return origin;
    }
    if let Some(p) = hovered_column(c, pointer, anchor, within) {
        let right = p.x + c.tooltip_offset;
        let left = p.x - c.tooltip_offset - size.x;
        let prefer_left = within.center().x > viewport.center().x;
        let x = if left >= viewport.left() + edge && (prefer_left || right + size.x > viewport.right() - edge) { left } else { right };
        let room = viewport.shrink(edge);
        let top = (p.y - f32::midpoint(size.y, 0.0)).clamp(room.top(), (room.bottom() - size.y).max(room.top()));
        return egui::pos2(tip_left(c, x, size.x, viewport), top);
    }
    let x = match c.tooltip_align {
        ChromeTooltipAlign::Cursor => pointer.filter(|p| anchor.contains(*p)).map_or(anchor.right(), |p| p.x) + c.tooltip_offset,
        ChromeTooltipAlign::Above | ChromeTooltipAlign::Below => anchor.center().x - f32::midpoint(size.x, 0.0),
    };
    let body = egui::Rect::from_min_max(egui::pos2(within.left(), (within.top() + band).min(within.bottom())), within.max);
    if anchor.top() < body.top() {
        return egui::pos2(tip_left(c, x, size.x, viewport), tip_top(c, anchor, size.y, viewport, viewport.top() + edge, true));
    }
    if anchor.width() > anchor.height() {
        return row_card_origin(c, x, anchor, body, size, viewport);
    }
    let floor = body.top().max(viewport.top() + edge);
    egui::pos2(tip_left(c, x, size.x, viewport), tip_top(c, anchor, size.y, viewport, floor, c.tooltip_align == ChromeTooltipAlign::Below))
}

fn row_card_origin(c: &ChromeStyle, x: f32, anchor: egui::Rect, body: egui::Rect, size: Vec2, viewport: egui::Rect) -> egui::Pos2 {
    let edge = c.text_tooltip_edge;
    let view = viewport.shrink(edge);
    let room = body.intersect(view);
    if size.y <= room.height() {
        let top = anchor.top().clamp(room.top(), room.bottom() - size.y);
        let after = anchor.right() + c.popover_gap;
        if after + size.x <= room.right() {
            return egui::pos2(after, top);
        }
        let before = anchor.left() - c.popover_gap - size.x;
        if before >= room.left() {
            return egui::pos2(before, top);
        }
    }
    let x = if size.x <= room.width() { room.left().max(anchor.left().min(x)).min(room.right() - size.x) } else { tip_left(c, x, size.x, viewport) };
    let below = anchor.bottom() + c.popover_gap;
    let above = anchor.top() - c.popover_gap - size.y;
    let y = if below + size.y <= room.bottom() {
        below
    } else if above >= room.top() {
        above
    } else if below + size.y <= view.bottom() {
        below
    } else if above >= view.top() {
        above
    } else {
        below.min(view.bottom() - size.y).max(view.top())
    };
    egui::pos2(x, y)
}

fn outside_ring(c: &ChromeStyle, pointer: Option<egui::Pos2>, at: CardPlace, hole: egui::Rect, size: Vec2, viewport: egui::Rect) -> egui::Pos2 {
    let named = at.anchor.width() > at.anchor.height() + c.control_stroke;
    let hovered = match pointer.filter(|p| !named && at.within.contains(*p)) {
        Some(p) => egui::Rect::from_pos(p).expand(c.tooltip_offset),
        None => at.anchor.expand(c.popover_gap),
    };
    let hole = hole.expand(c.popover_gap);
    let room = viewport.shrink(c.text_tooltip_edge);
    let last = (room.max - size).max(room.min);
    let away = hovered.center() - hole.center();
    let away = away / away.abs().max_elem().max(f32::EPSILON);
    let reach = egui::Rect::from_center_size(hovered.center(), hovered.size() + size);
    let wanted = egui::Rect::from_center_size(reach.center() + away * (reach.max - reach.center()), size).min.clamp(room.min, last);
    let parts: Vec<egui::Rect> = [Some(hole), Some(hovered), at.label.map(|label| label.expand(c.popover_gap))].into_iter().flatten().collect();
    let xs: Vec<f32> = std::iter::once(wanted.x).chain(parts.iter().flat_map(|part| [part.right(), part.left() - size.x])).collect();
    let ys: Vec<f32> = std::iter::once(wanted.y).chain(parts.iter().flat_map(|part| [part.bottom(), part.top() - size.y])).collect();
    let covers = |origin: egui::Pos2, part: egui::Rect| egui::Rect::from_min_size(origin, size).intersect(part).size().min_elem() >= c.control_stroke;
    let nearest = |clear_of: &[egui::Rect]| {
        xs.iter()
            .flat_map(|&x| ys.iter().map(move |&y| egui::pos2(x, y)))
            .filter(|&origin| origin.clamp(room.min, last) == origin && !clear_of.iter().any(|&part| covers(origin, part)))
            .min_by(|a, b| a.distance_sq(wanted).total_cmp(&b.distance_sq(wanted)))
    };
    (1..=parts.len()).rev().find_map(|kept| nearest(&parts[..kept])).unwrap_or(wanted)
}

fn card_lines(c: &ChromeStyle, tip: &Tooltip) -> Vec<TipRow> {
    let rows = crate::CARD_ROWS.get().expect("call app_ui::install before drawing hover cards");
    rows(tip, c.tooltip_rows_count as usize, c.tooltip_list_count as usize)
}

fn card(ctx: &egui::Context, on: &Kit, tip: &Tooltip, shown: Option<&CardShown>) -> Arc<card::Card> {
    let text = crate::menu::measure(ctx);
    let room = ctx.content_rect().width() - on.c.popover_edge - on.c.popover_edge;
    match shown.map(|shown| &shown.card).filter(|card| card.says(tip, &text, room)) {
        Some(card) => Arc::clone(card),
        None => Arc::new(card::Card::new(on, text, tip, card_lines(&on.c, tip), room)),
    }
}

pub fn card_printed(ctx: &egui::Context, kit: &Kit, tip: &Tooltip) -> Vec<(String, String)> {
    card(ctx, &kit.floating(), tip, None).printed()
}

#[derive(Clone)]
struct CardShown {
    started: f64,
    frame: u64,
    within: egui::Rect,
    at: egui::Pos2,
    card: Arc<card::Card>,
    width: f32,
    viewport: egui::Rect,
    laid: Arc<crate::menu::Laid>,
}

impl CardShown {
    fn glided(&self, ctx: &egui::Context, kit: &Kit, target: egui::Pos2) -> egui::Pos2 {
        let left = target - self.at;
        if kit.reduced || left.length() <= kit.c.control_stroke {
            return target;
        }
        crate::menu::mark_moving(ctx);
        let step = ctx.input(|input| input.stable_dt) / kit.tokens.motion.scroll.seconds().max(f32::EPSILON);
        self.at + left * (1.0 - (-step).exp())
    }
}

pub fn tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, tip: &Tooltip, at: CardPlace, pointer: Option<egui::Pos2>) {
    let CardPlace { anchor, within, hole, .. } = at;
    if any_popover_open(ctx) {
        return;
    }
    let on = kit.floating();
    let c = &on.c;
    let viewport = ctx.content_rect();
    let frame_nr = ctx.cumulative_frame_nr();
    if let Some(click) = tip.click {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        if matches!(click, widget_core::tooltip::Click::Hide | widget_core::tooltip::Click::Show) {
            let plate = egui::LayerId::new(egui::Order::Middle, id.with("legend plate"));
            let rounding = kit.tokens.radius.get(c.chip_radius);
            ctx.layer_painter(plate).rect_filled(anchor.expand(c.tooltip_mark_gap), rounding, kit.ink(c.row_hover_band));
        }
    }
    let shown_key = id.with("card shown");
    let shown = ctx.data(|data| data.get_temp::<CardShown>(shown_key)).filter(|shown| shown.frame.saturating_add(1) >= frame_nr && shown.within == within);
    let card = card(ctx, &on, tip, shown.as_ref());
    if !card.headed() && card.is_empty() {
        return;
    }
    let track = hole.is_none() && !card.is_empty() && hovered_column(c, pointer, anchor, within).is_some();
    let held_key = id.with("tip held width");
    let held = ctx.data(|data| data.get_temp::<(f32, u64, egui::Rect)>(held_key)).filter(|(_, last, over)| track && last.saturating_add(1) >= frame_nr && *over == within);
    let wanted = card.width();
    let width = held.map(|(width, ..)| width).filter(|&width| width >= wanted && width - wanted <= c.tooltip_value_gap).unwrap_or(wanted);
    let started = shown.as_ref().map_or_else(|| ctx.input(|input| input.time), |shown| shown.started);
    let opacity = crate::menu::eased(ctx, kit, scene_style::Motion { duration_ms: c.text_tooltip_fade_ms, easing: kit.tokens.motion.overlay_in.easing }, started);
    let room = viewport.shrink(c.text_tooltip_edge);
    let shape = crate::menu::Surface {
        id,
        label: "",
        order: egui::Order::Tooltip,
        padding: if card.compact() { Vec2::new(c.text_tooltip_pad_x, c.text_tooltip_pad_y) } else { Vec2::ZERO },
        width: None,
        min_width: 0.0,
        max_height: Some(room.height()),
        interactable: false,
        scrim: false,
        radius: Some(c.tooltip_radius),
        material: scene_style::FloatingSurface::Hover, page: false,
        elevation: Some(c.tooltip_elevation),
        kept: shown.as_ref().filter(|shown| Arc::ptr_eq(&shown.card, &card) && shown.width == width && shown.viewport == viewport).map(|shown| Arc::clone(&shown.laid)),
    };
    let place = |size: Vec2| {
        if tip.names_all {
            let below = tip_top(c, anchor, size.y, viewport, viewport.top() + c.text_tooltip_edge, true);
            return egui::pos2(tip_left(c, anchor.left() - c.tooltip_pad_x, size.x, viewport), below);
        }
        let mut origin = hole.map_or_else(|| card_origin(c, pointer, anchor, within, kit.bar, size, viewport, !tip.inside), |hole| outside_ring(c, pointer, at, hole, size, viewport));
        if track && tip.hour.is_some() {
            let above_axis = anchor.bottom() - size.y;
            origin.y = origin.y.min(above_axis.max(viewport.top() + c.text_tooltip_edge));
        }
        shown.as_ref().map_or(origin, |shown| shown.glided(ctx, kit, origin))
    };
    let hosted = crate::menu::surface(ctx, &on, &shape, PopoverScope::opened(shown.is_none(), false), opacity, place, |m| card.draw(m, width, room.width()));
    ctx.data_mut(|data| data.insert_temp(shown_key, CardShown { started, frame: frame_nr, within, at: hosted.rect.min, card, width, viewport, laid: hosted.laid }));
    if track {
        ctx.data_mut(|data| data.insert_temp(held_key, (width, frame_nr, within)));
    }
}


pub fn drafted(ctx: &egui::Context, id: egui::Id, saved: String) -> String {
    if ctx.memory(|memory| memory.has_focus(id)) {
        ctx.data(|data| data.get_temp::<String>(id)).unwrap_or(saved)
    } else {
        saved
    }
}

pub fn keep(ctx: &egui::Context, id: egui::Id, text: &str) {
    ctx.data_mut(|data| data.insert_temp(id, text.to_owned()));
}
