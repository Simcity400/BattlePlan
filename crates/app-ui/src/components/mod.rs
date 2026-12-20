pub mod calendar;
pub mod picker;

use std::f32::consts::FRAC_PI_2;

use egui::{Color32, CornerRadius, FontId, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, RadiusRole, Tokens, TypeRole};
use widget_core::{TipRow, TipValue, Tone, Tooltip};

use crate::icons::{self, Icon};

pub use app_base::chrome_host::pixels;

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

    pub fn autofocus(&mut self, response: &Response) {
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

    pub fn consume_escape(&mut self) {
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

    pub fn reserve_icon_slot(mut self, reserve: bool) -> Self {
        self.reserve_icon_slot = reserve;
        self
    }

    pub fn confirm(mut self, confirmation: Confirmation<'a>) -> Self {
        self.confirm = Some(confirmation);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextMenuOutcome {
    pub chosen: Option<usize>,
    pub closed: bool,
}

const ACTIVE_POPOVERS_KEY: &str = "battleplan active popovers";
const OPEN_POPOVERS_KEY: &str = "battleplan open popovers";
pub const FOCUS_DELETE: &str = "battleplan focus popover delete";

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

pub fn popover_placement(c: &ChromeStyle, anchor: AnchorRect, size: Vec2, viewport: egui::Rect, align: PopoverAlign) -> egui::Pos2 {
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

pub fn record_active_popover(ctx: &egui::Context, id: egui::Id, active: bool) {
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

pub fn popover_is_open(ctx: &egui::Context, id: egui::Id) -> bool {
    managed_map(ctx).into_iter().any(|(entry, state)| entry == id && state.open)
}

pub fn popover_open(ctx: &egui::Context, id: egui::Id, opener: Option<egui::Id>) {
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

pub fn popover_close(ctx: &egui::Context, id: egui::Id, restore_focus: bool) {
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

pub fn popover_toggle(ctx: &egui::Context, id: egui::Id, opener: Option<egui::Id>) -> bool {
    if popover_is_open(ctx, id) {
        popover_close(ctx, id, true);
        false
    } else {
        popover_open(ctx, id, opener);
        true
    }
}

pub fn popover_opener(ctx: &egui::Context, id: egui::Id) -> Option<egui::Id> {
    managed_map(ctx).into_iter().find(|(entry, _)| *entry == id).and_then(|(_, state)| state.opener)
}

pub fn any_popover_open(ctx: &egui::Context) -> bool {
    any_popover_except(ctx, None)
}

pub(crate) fn any_popover_except(ctx: &egui::Context, except: Option<egui::Id>) -> bool {
    active(ctx).iter().any(|entry| Some(entry.id) != except) || managed_map(ctx).into_iter().any(|(id, state)| state.open && Some(id) != except)
}

pub fn menu_keys(ctx: &egui::Context, enabled_ids: &[egui::Id]) {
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

pub fn context_menu(ctx: &egui::Context, kit: &Kit, id: egui::Id, anchor: AnchorRect, label: &str, items: &[MenuItem<'_>]) -> ContextMenuOutcome {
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

pub fn tooltip_origin(c: &ChromeStyle, anchor: egui::Rect, surface: Option<egui::Rect>, size: Vec2, viewport: egui::Rect) -> egui::Pos2 {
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

pub fn text_tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, anchor: egui::Rect, compact: bool) {
    text_tooltip_in(ctx, kit, id, text, anchor, None, compact);
}

pub fn header_reading(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, chip: egui::Rect) {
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
    let shape = crate::menu::Surface { id, label: "", order: egui::Order::Tooltip, padding: Vec2::new(c.text_tooltip_pad_x, pad_y), width: None, min_width: 0.0, max_height: None, interactable: false, scrim: false, radius: Some(c.overlay_radius), material: scene_style::FloatingSurface::Hover, elevation: Some(c.tooltip_elevation) };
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

pub fn on_hover_tooltip(response: Response, kit: &Kit, text: &str, compact: bool) -> Response {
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
        let surface = popover_surface(&response.ctx, response.layer_id);
        text_tooltip_in(&response.ctx, kit, response.id.with("hover tip"), text, response.rect, surface, compact);
    }
    response
}

pub use chrome_controls::status::{DETAILS, Layout as StatusLayout, Press, Status, Tone as StatusTone};

pub fn reason_tip(response: Response, kit: &Kit, text: &str) -> Response {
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

pub fn status_act(press: Option<Press>, shown: &Status<'_>, action: impl FnOnce() -> Option<crate::chrome::Act>) -> Option<crate::chrome::Act> {
    match press? {
        Press::Action => action(),
        Press::Details => crate::chrome::FailureDetail::of(shown).map(crate::chrome::Act::ShowDetail),
        Press::Copy => shown.details.map(|detail| crate::chrome::Act::CopyText(detail.to_owned())),
    }
}

pub fn button(ui: &mut Ui, kit: &Kit, kind: Kind, size: Size, label: &str) -> Response {
    chrome_controls::button(ui, &kit.c, &kit.tokens, kind, size, label)
}

pub fn button_with_icon(ui: &mut Ui, kit: &Kit, kind: Kind, size: Size, icon: Icon, label: &str) -> Response {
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

pub fn status_over(ctx: &egui::Context, kit: &Kit, id: egui::Id, area: egui::Rect, shown: Option<&Status<'_>>) -> Option<Press> {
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
pub enum EmptyPress {
    Primary,
    Secondary,
}

pub fn bare_empty_state(ui: &mut Ui, kit: &Kit, id: egui::Id, state: &EmptyState<'_>, hint: Option<&str>, secondary: Option<(Option<Icon>, &str)>) -> Option<EmptyPress> {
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

fn tip_value(c: &ChromeStyle, row: &TipRow) -> (String, TypeRole, ColourRole) {
    let (text, missing) = crate::details::layout::value_text(&row.value);
    if row.label.is_empty() && matches!(row.value, TipValue::List(_)) {
        return (text, TypeRole::Label, c.overlay_quiet_ink);
    }
    if missing || row.tone == Tone::Muted {
        return (text, c.tooltip_font, c.overlay_quiet_ink);
    }
    let ink = if row.strong && row.tone == Tone::Default { c.tooltip_accent_ink } else { tone_ink(c, row.tone) };
    (text, c.tooltip_value_font, ink)
}

fn tooltip_rule(m: &mut crate::menu::build::Menu<'_>, c: &ChromeStyle, gap: f32) {
    use taffy::prelude::{auto, length, zero};
    m.add(
        taffy::Style {
            size: taffy::Size { width: auto(), height: length(c.control_stroke) },
            margin: taffy::Rect { left: zero(), right: zero(), top: length((c.tooltip_rule_above - gap).max(0.0)), bottom: length((c.tooltip_rule_below - gap).max(0.0)) },
            flex_shrink: 0.0,
            ..Default::default()
        },
        crate::menu::Kind::Rule,
    );
}

fn hovered_column(c: &ChromeStyle, pointer: Option<egui::Pos2>, anchor: egui::Rect, within: egui::Rect) -> Option<egui::Pos2> {
    pointer.filter(|p| {
        c.tooltip_align == scene_style::ChromeTooltipAlign::Cursor
            && anchor.height() > anchor.width()
            && within.contains(*p)
            && anchor.y_range().contains(p.y)
    })
}

use widget_core::tooltip::{Listed, PAIR};

fn spaced(widths: &[f32], gap: f32) -> f32 {
    widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32
}

fn fit_list(list: &Listed, room: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    if list.items.len() <= 1 || width(&list.words()) <= room {
        return None;
    }
    let kept = |keep: usize| list.clone().capped(keep).words();
    (1..list.items.len()).rev().map(kept).find(|said| width(said) <= room).or_else(|| Some(kept(1)))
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

pub fn card_origin(c: &ChromeStyle, pointer: Option<egui::Pos2>, anchor: egui::Rect, within: egui::Rect, band: f32, size: Vec2, viewport: egui::Rect, beside: bool) -> egui::Pos2 {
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

fn summary_lines(tip: &Tooltip, most: usize, listed: usize) -> Vec<TipRow> {
    let mut lines = tip.listed(listed);
    let keep = most.max(1);
    if lines.len() <= keep {
        return lines;
    }
    let mut last = keep - 1;
    if last > 0 && !lines[last - 1].strong
        && let Some(at) = lines[last..].iter().position(|row| row.strong && !row.value.printed().0.is_empty())
    {
        let lit = lines.remove(last + at);
        lines.insert(last - 1, lit);
    }
    if last > 0 && lines[last].indent && !lines[last - 1].indent && lines[last - 1].value.printed().0.is_empty() {
        last -= 1;
    }
    let cut = &lines[last..];
    let joins = |a: &TipRow, b: &TipRow| {
        (a.indent && b.indent) || (!a.indent && !b.indent && !a.label.is_empty() && a.label == b.label)
    };
    let run = last > 0 && cut.iter().all(|row| joins(&lines[last - 1], row));
    let parents = cut.iter().any(|row| !row.indent);
    let named = |row: &TipRow| {
        if row.label.is_empty() || (run && !row.indent) { row.value.printed().0 } else { row.label.clone() }
    };
    let items = Listed::of(cut.iter().filter(|row| !parents || !row.indent).map(named));
    let label = if run && !lines[last].indent { lines[last].label.clone() } else { String::new() };
    lines[last] = TipRow { indent: lines[last].indent && run, ..TipRow::new(label, TipValue::List(items.capped(listed))) };
    lines.truncate(last + 1);
    lines
}

fn card_lines(c: &ChromeStyle, tip: &Tooltip) -> Vec<TipRow> {
    let mut lines = summary_lines(tip, c.tooltip_rows_count as usize, c.tooltip_list_count as usize);
    lines.retain(|row| !row.label.trim().is_empty() || !row.value.printed().0.trim().is_empty() || tip.row_hour(row).is_some());
    if let Some(first) = lines.iter_mut().find(|row| row.swatch.is_some()) {
        first.divider = true;
    }
    lines
}

fn drawn_key() -> egui::Id {
    egui::Id::new("tooltip drawn lines")
}

pub fn card_printed(ctx: &egui::Context, c: &ChromeStyle, tip: &Tooltip) -> Vec<(String, String)> {
    let drawn = ctx.data(|d| d.get_temp::<std::sync::Arc<(Tooltip, Vec<(String, String)>)>>(drawn_key()));
    match drawn {
        Some(drawn) if drawn.0 == *tip => drawn.1.clone(),
        _ => card_lines(c, tip).into_iter().map(|row| (row.label, row.value.printed().0)).collect(),
    }
}

pub fn tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, tip: &Tooltip, anchor: egui::Rect, within: egui::Rect, pointer: Option<egui::Pos2>) {
    if any_popover_open(ctx) {
        return;
    }
    let on = kit.floating();
    let c = &on.c;
    let viewport = ctx.content_rect();
    let frame_nr = ctx.cumulative_frame_nr();
    let held_key = id.with("tip held size");
    let (title, sub, hour_line) = tip.heading();
    let title = if tip.title_seen { String::new() } else { title };
    let outside = !tip.inside;
    let lines = card_lines(c, tip);
    let pictures = tip.art.iter().chain(&tip.pair_art).filter(|_| !tip.title_seen);
    let count = pictures.clone().count();
    if let Some(click) = tip.click {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        if matches!(click, widget_core::tooltip::Click::Hide | widget_core::tooltip::Click::Show) {
            let plate = egui::LayerId::new(egui::Order::Middle, id.with("legend plate"));
            let rounding = kit.tokens.radius.get(c.chip_radius);
            ctx.layer_painter(plate).rect_filled(anchor.expand(c.tooltip_mark_gap), rounding, kit.ink(c.row_hover_band));
        }
    }
    let headed = !title.trim().is_empty() || sub.is_some() || hour_line.is_some();
    if !headed && lines.is_empty() {
        return;
    }
    let single = lines.is_empty() && sub.is_none() && hour_line.is_none();
    let compact = single || (!headed && lines.len() == 1);
    let title_role = if single { TypeRole::Label } else { c.tooltip_title_font };
    let padding = if compact { Vec2::new(c.text_tooltip_pad_x, c.text_tooltip_pad_y) } else { Vec2::new(c.tooltip_pad_x, c.tooltip_pad_y) };
    let track = !lines.is_empty() && hovered_column(c, pointer, anchor, within).is_some();
    let held = if track {
        ctx.data(|data| data.get_temp::<(Vec2, u64, egui::Rect)>(held_key))
            .filter(|(_, last, over)| last.saturating_add(1) >= frame_nr && *over == within)
            .map_or(Vec2::ZERO, |(size, ..)| size)
    } else {
        Vec2::ZERO
    };
    let room = viewport.shrink(c.text_tooltip_edge);
    let shape = crate::menu::Surface {
        id,
        label: "",
        order: egui::Order::Tooltip,
        padding,
        width: None,
        min_width: if compact || lines.is_empty() { 0.0 } else { c.tooltip_min_width.max(held.x).min(room.width()) },
        max_height: Some(room.height()),
        interactable: false,
        scrim: false,
        radius: Some(c.tooltip_radius),
        material: scene_style::FloatingSurface::Hover,
        elevation: Some(c.tooltip_elevation),
    };
    let place = |size: Vec2| {
        let mut origin = card_origin(c, pointer, anchor, within, kit.bar, size, viewport, outside);
        if track && tip.hour.is_some() {
            let above_axis = anchor.bottom() - size.y;
            origin.y = origin.y.min(above_axis.max(viewport.top() + c.text_tooltip_edge));
        }
        origin
    };
    let measure = crate::menu::measure(ctx);
    let natural = |text: &str, role: TypeRole| measure.width(text, &on.tokens.type_scale.get(role)).ceil();
    let title_pair = tip.pair.as_ref().filter(|_| !title.is_empty()).map(|p| (p.from.as_str(), p.to.as_str()));
    let pair_line = match (&tip.art, &tip.pair_art, title_pair) {
        (Some(_), Some(_), Some((a, b))) => spaced(&[c.tooltip_row_flag_width, natural(a, title_role), natural(PAIR.trim(), title_role), c.tooltip_row_flag_width, natural(b, title_role)], c.tooltip_head_gap) + padding.x + padding.x,
        _ => 0.0,
    };
    let row_pairs = lines
        .iter()
        .filter(|row| !matches!(&row.value, TipValue::Pair(_)))
        .filter_map(|row| match (&row.art, &row.pair_art, &row.pair) {
            (Some(_), Some(_), Some(widget_core::tooltip::Pair { from: a, to: b })) => {
                let role = if row.strong { c.tooltip_value_font } else { c.tooltip_font };
                let (text, value_role, _) = tip_value(c, row);
                let indent = if row.indent { c.tooltip_swatch_size + c.tooltip_mark_gap } else { 0.0 };
                let value = if text.is_empty() { 0.0 } else { c.tooltip_value_gap + natural(&text, value_role) };
                Some(indent + spaced(&[c.tooltip_row_flag_width, natural(a, role), natural(PAIR.trim(), role), c.tooltip_row_flag_width, natural(b, role)], c.tooltip_mark_gap) + value + padding.x + padding.x)
            }
            _ => None,
        })
        .fold(0.0, f32::max);
    let outer = c.tooltip_max_width.max(pair_line).max(row_pairs).min(viewport.width() - c.popover_edge - c.popover_edge);
    let inner = (outer - padding.x - padding.x).max(0.0);
    let fitted: Vec<Option<String>> = lines
        .iter()
        .map(|row| match &row.value {
            TipValue::List(list) => {
                let (_, value_role, _) = tip_value(c, row);
                fit_list(list, (inner - c.tooltip_swatch_size - c.tooltip_mark_gap).max(0.0), |said| natural(said, value_role))
            }
            _ => None,
        })
        .collect();
    let printed: Vec<(String, String)> = lines.iter().zip(&fitted).map(|(row, fit)| (row.label.clone(), fit.clone().unwrap_or_else(|| row.value.printed().0))).collect();
    ctx.data_mut(|d| d.insert_temp(drawn_key(), std::sync::Arc::new((tip.clone(), printed))));
    let keyed = tip.keys.as_deref().and_then(|text| text.parse::<app_state::keys::Chord>().ok()).map_or(0.0, |chord| {
        let caps = chrome_controls::metrics::keycap(c, chrome_controls::Density::Menu);
        let parts = chord.parts();
        c.tooltip_head_gap + parts.iter().map(|part| (natural(part, caps.font) + caps.pad_x + caps.pad_x).max(caps.min_width)).sum::<f32>() + caps.gap * parts.len().saturating_sub(1) as f32
    });
    let subtitles = [sub.as_deref(), hour_line.as_deref()];
    let named = subtitles.iter().flatten().map(|line| natural(line, TypeRole::Label)).fold(natural(&title, title_role) + keyed, f32::max);
    let small_flag = count > 1 || (single && tip.art.as_ref().is_some_and(widget_core::Art::is_flag));
    let (art_width, art_height) = if small_flag { (c.tooltip_row_flag_width, c.tooltip_row_flag_height) } else { (c.tooltip_flag_width, c.tooltip_flag_height) };
    let flags = count as f32 * (art_width + c.tooltip_head_gap);
    let head = named.min((inner - flags).max(0.0));
    let pair = match (&tip.art, &tip.pair_art, title_pair) {
        (Some(from), Some(to), Some((a, b))) if tip.keys.is_none() => {
            let line = spaced(&[art_width, natural(a, title_role), natural(PAIR.trim(), title_role), art_width, natural(b, title_role)], c.tooltip_head_gap);
            Some((from.clone(), a, to.clone(), b, line <= inner))
        }
        _ => None,
    };
    let mut columns = [0.0_f32; 2];
    let mut reading_width = 0.0_f32;
    let mut label_column = 0.0_f32;
    for row in &lines {
        if !row.label.is_empty() && !row.value.printed().0.is_empty() {
            let font = if row.strong { c.tooltip_value_font } else { c.tooltip_font };
            let mut width = natural(&row.label, font);
            if row.swatch.is_some() {
                width += c.tooltip_swatch_size + c.tooltip_mark_gap;
            }
            if row.label_icon.is_some() {
                width += if row.indent { c.tooltip_flag_width } else { c.tooltip_row_flag_width } + c.tooltip_mark_gap;
            } else if row.indent {
                width += c.tooltip_swatch_size + c.tooltip_mark_gap;
            }
            if row.art.as_ref().is_some_and(widget_core::Art::is_flag) && !matches!(row.value, TipValue::Text(_)) {
                width += c.tooltip_row_flag_width + c.tooltip_mark_gap;
            }
            if width < inner - c.tooltip_value_gap {
                label_column = label_column.max(width);
            }
        }
        if let TipValue::WithCount { figure, .. } = &row.value {
            reading_width = reading_width.max(natural(figure, c.tooltip_value_font));
        }
        if let TipValue::Comparison { heads, values, .. } = &row.value {
            for (i, width) in columns.iter_mut().enumerate() {
                *width = width.max(natural(&heads[i], TypeRole::Label)).max(natural(&values[i], c.tooltip_value_font));
            }
        }
    }
    let hosted = crate::menu::surface(ctx, &on, &shape, PopoverScope::opened(false, false), 1.0, place, |m| {
        m.boxed(taffy::Style { max_size: taffy::Size { width: taffy::prelude::length(inner), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| {
            if let Some((from, a, to, b, one_line)) = &pair {
                let name = |m: &mut crate::menu::build::Menu<'_>, said: &str, lead: f32| {
                    let width = natural(said, title_role).min((inner - lead).max(0.0));
                    m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| m.wrapped(said, title_role, c.overlay_ink));
                };
                if *one_line {
                    m.row(c.tooltip_head_gap, |m| {
                        m.flag(from.clone(), art_width, art_height);
                        m.text(a, title_role, c.overlay_ink);
                        m.text(PAIR.trim(), title_role, c.tooltip_accent_ink);
                        m.flag(to.clone(), art_width, art_height);
                        m.text(b, title_role, c.overlay_ink);
                    });
                } else {
                    let arrow = natural(PAIR.trim(), title_role) + c.tooltip_head_gap;
                    m.row(c.tooltip_head_gap, |m| {
                        m.space_x(arrow);
                        m.flag(from.clone(), art_width, art_height);
                        name(m, a, arrow + art_width + c.tooltip_head_gap + c.tooltip_head_gap);
                    });
                    m.row(c.tooltip_head_gap, |m| {
                        m.text(PAIR.trim(), title_role, c.tooltip_accent_ink);
                        m.flag(to.clone(), art_width, art_height);
                        name(m, b, arrow + art_width + c.tooltip_head_gap + c.tooltip_head_gap);
                    });
                }
                for line in subtitles.into_iter().flatten() {
                    m.text(line, TypeRole::Label, c.overlay_quiet_ink);
                }
            }
            m.row(c.tooltip_head_gap, |m| {
                if pair.is_some() || !headed {
                    return;
                }
                for art in pictures {
                    m.flag(art.clone(), art_width, art_height);
                }
                m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(head), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| {
                    match tip.keys.as_deref().and_then(|text| text.parse::<app_state::keys::Chord>().ok()) {
                        Some(chord) => {
                            m.row(c.tooltip_head_gap, |m| {
                                m.text(&title, title_role, c.overlay_ink);
                                m.keycaps(chord, chrome_controls::Density::Menu, &[]);
                            });
                        }
                        None if title.is_empty() => {}
                        None => m.wrapped(&title, title_role, c.overlay_ink),
                    }
                    for line in subtitles.into_iter().flatten() {
                        m.wrapped(line, TypeRole::Label, c.overlay_quiet_ink);
                    }
                });
            });
            if !lines.is_empty() && headed {
                tooltip_rule(m, c, 0.0);
            }
            m.column(c.tooltip_row_gap, |m| {
                for (index, (row, fit)) in lines.iter().zip(&fitted).enumerate() {
                    let comparison = match &row.value {
                        TipValue::Comparison { heads, values, tones } => Some((heads, values, tones)),
                        _ => None,
                    };
                    let starts = comparison.is_some_and(|(heads, ..)| index == 0 || !matches!(&lines[index - 1].value, TipValue::Comparison { heads: prior, .. } if prior == heads));
                    if (row.divider || starts) && index > 0 {
                        tooltip_rule(m, c, c.tooltip_row_gap);
                    }
                    let (role, ink) = if row.strong { (c.tooltip_value_font, c.overlay_ink) } else { (c.tooltip_font, c.overlay_quiet_ink) };
                    let (text, value_role, value_ink) = tip_value(c, row);
                    let text = fit.clone().unwrap_or(text);
                    let counts = text.contains(" ×") && row.tone == Tone::Default;
                    let (value_role, value_ink) = if counts { (c.tooltip_font, c.overlay_ink) } else { (value_role, value_ink) };
                    let value_text = |m: &mut crate::menu::Menu<'_>, font, ink, most| {
                        if counts {
                            m.multiline(&text, font, ink, crate::menu::Lines::Counts(most, c.tooltip_accent_ink));
                        } else {
                            m.lines(&text, font, ink, most);
                        }
                    };
                    if let Some((heads, values, tones)) = comparison {
                        let line = |m: &mut crate::menu::build::Menu<'_>, label: &str, cells: &[String; 2], font, colours: [ColourRole; 2]| {
                            m.row(c.tooltip_value_gap, |m| {
                                m.boxed(taffy::Style { flex_grow: 1.0, ..crate::menu::build::column(0.0) }, |m| m.wrapped(label, role, ink));
                                for ((cell, width), colour) in cells.iter().zip(columns).zip(colours) {
                                    m.boxed(taffy::Style {
                                        size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() },
                                        align_items: taffy::AlignItems::FLEX_START,
                                        ..crate::menu::build::column(0.0)
                                    }, |m| m.wrapped(cell, font, colour));
                                }
                            });
                        };
                        if starts {
                            line(m, "", heads, TypeRole::Label, [c.overlay_quiet_ink; 2]);
                        }
                        let inks = tones.map(|tone| if tone == Tone::Default { value_ink } else { tone_ink(c, tone) });
                        line(m, &row.label, values, value_role, inks);
                        continue;
                    }
                    let pair_value = match (&row.art, &row.pair_art, &row.value) {
                        (Some(from), Some(to), TipValue::Pair(p)) => Some((from.clone(), p.from.clone(), to.clone(), p.to.clone())),
                        _ => None,
                    };
                    if let Some((from, a, to, b)) = &pair_value {
                        let (fw, fh) = (c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                        let room = (inner - if row.indent { c.tooltip_swatch_size + c.tooltip_mark_gap } else { 0.0 }).max(0.0);
                        let pair_w = spaced(&[fw, natural(a, value_role), natural(PAIR.trim(), value_role), fw, natural(b, value_role)], c.tooltip_mark_gap);
                        let one_line = row.label.is_empty() || natural(&row.label, role) + c.tooltip_value_gap + pair_w <= room;
                        let pair_line = |m: &mut crate::menu::build::Menu<'_>| {
                            m.row(c.tooltip_mark_gap, |m| {
                                m.flag(from.clone(), fw, fh);
                                m.text(a, value_role, value_ink);
                                m.text(PAIR.trim(), value_role, c.tooltip_accent_ink);
                                m.flag(to.clone(), fw, fh);
                                m.text(b, value_role, value_ink);
                            });
                        };
                        m.row(c.tooltip_mark_gap, |m| {
                            if row.indent {
                                m.space_x(c.tooltip_swatch_size);
                            }
                            if one_line {
                                if !row.label.is_empty() {
                                    m.label(&row.label, role, ink, false);
                                }
                                pair_line(m);
                            } else {
                                m.column(0.0, |m| {
                                    m.label(&row.label, role, ink, false);
                                    pair_line(m);
                                });
                            }
                        });
                        continue;
                    }
                    let pair_label = match (&row.art, &row.pair_art, &row.pair) {
                        (Some(from), Some(to), Some(widget_core::tooltip::Pair { from: a, to: b })) => {
                            let (fw, fh) = (c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                            let room = (inner - if row.indent { c.tooltip_swatch_size + c.tooltip_mark_gap } else { 0.0 }).max(0.0);
                            let width = spaced(&[fw, natural(a, role), natural(PAIR.trim(), role), fw, natural(b, role)], c.tooltip_mark_gap);
                            (width <= room).then(|| (from.clone(), a.to_owned(), to.clone(), b.to_owned(), fw, fh, room, width))
                        }
                        _ => None,
                    };
                    if let Some((from, a, to, b, fw, fh, room, width)) = &pair_label {
                        let hour = tip.row_hour(row).map(widget_core::date::format_date_time);
                        let one_line = text.is_empty() || width + c.tooltip_value_gap + natural(&text, value_role) <= *room;
                        let pair_line = |m: &mut crate::menu::build::Menu<'_>| {
                            m.row(c.tooltip_mark_gap, |m| {
                                m.flag(from.clone(), *fw, *fh);
                                m.text(a, role, ink);
                                m.text(PAIR.trim(), role, c.tooltip_accent_ink);
                                m.flag(to.clone(), *fw, *fh);
                                m.text(b, role, ink);
                            });
                        };
                        let value = |m: &mut crate::menu::build::Menu<'_>| {
                            if !text.is_empty() {
                                value_text(m, value_role, value_ink, c.tooltip_value_lines_count as usize);
                            }
                            if let Some(hour) = &hour {
                                m.text(hour, TypeRole::Label, c.overlay_quiet_ink);
                            }
                        };
                        m.row(c.tooltip_mark_gap, |m| {
                            if row.indent {
                                m.space_x(c.tooltip_swatch_size);
                            }
                            if one_line {
                                pair_line(m);
                                m.boxed(taffy::Style { margin: taffy::Rect { left: taffy::prelude::length(c.tooltip_value_gap - c.tooltip_mark_gap), right: taffy::prelude::zero(), top: taffy::prelude::zero(), bottom: taffy::prelude::zero() }, align_items: taffy::AlignItems::FLEX_START, ..crate::menu::build::column(0.0) }, value);
                            } else {
                                m.column(0.0, |m| {
                                    pair_line(m);
                                    value(m);
                                });
                            }
                        });
                        continue;
                    }
                    let icon = row.art.as_ref().filter(|art| !text.is_empty() && (!art.is_flag() || matches!(row.value, TipValue::Text(_))));
                    let art_width = row.art.as_ref().map(|art| if art.is_flag() || icon.is_none() { c.tooltip_row_flag_width } else { c.tooltip_flag_width });
                    let value_art = |m: &mut crate::menu::Menu<'_>, art: &widget_core::Art| {
                        if art.is_flag() {
                            m.flag(art.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                        } else {
                            m.art(art.clone(), c.tooltip_flag_width, c.tooltip_flag_height, 0.0);
                        }
                    };
                    let indent = row.indent && row.label_icon.is_none();
                    let label_width = row.label_icon.as_ref().map(|_| if row.indent { c.tooltip_flag_width } else { c.tooltip_row_flag_width });
                    let lead: f32 = [indent.then_some(c.tooltip_swatch_size), row.swatch.map(|_| c.tooltip_swatch_size), art_width, label_width].into_iter().flatten().map(|width| width + c.tooltip_mark_gap).sum();
                    m.row(c.tooltip_mark_gap, |m| {
                        if indent {
                            m.space_x(c.tooltip_swatch_size);
                        }
                        if let Some(sample) = row.swatch {
                            m.swatch(sample, c.tooltip_swatch_size, c.tooltip_swatch_radius);
                        }
                        if let Some(art) = &row.art && icon.is_none() {
                            m.flag(art.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                        }
                        if let (Some(art), Some(width)) = (&row.label_icon, label_width) {
                            let height = on.tokens.type_scale.get(c.tooltip_font).line_height;
                            m.inline_art(art.clone(), width, height);
                        }
                        let label = natural(&row.label, role);
                        if text.is_empty() && tip.row_hour(row).is_none() {
                            let width = label.min((inner - lead).max(0.0));
                            m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| m.wrapped(&row.label, role, ink));
                            return;
                        }
                        let room = (inner - lead).max(0.0);
                        let value = match &row.value {
                            TipValue::WithCount { count, .. } => spaced(&[natural(count, c.tooltip_font), natural("·", c.tooltip_font), reading_width], c.tooltip_mark_gap),
                            _ => natural(&text, value_role),
                        };
                        let hour = tip.row_hour(row).map(widget_core::date::format_date_time);
                        let crowded = label + value > room - c.tooltip_value_gap;
                        let first_word = row.label.split_whitespace().next().map_or(0.0, |word| natural(word, role));
                        let beside = !row.label.is_empty() && value + c.tooltip_value_gap + first_word <= room;
                        if row.label.is_empty() || (crowded && !beside) {
                            let (value_role, value_ink) = if value > room && !row.label.is_empty() && row.tone == Tone::Default {
                                (c.tooltip_font, c.overlay_ink)
                            } else {
                                (value_role, value_ink)
                            };
                            let width = label.max(value).max(hour.as_deref().map_or(0.0, |hour| natural(hour, TypeRole::Label))).min(room);
                            if let Some(icon) = icon {
                                value_art(m, icon);
                            }
                            m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| {
                                if !row.label.is_empty() {
                                    m.label(&row.label, role, ink, false);
                                }
                                value_text(m, value_role, value_ink, c.tooltip_value_lines_count as usize);
                                if let Some(hour) = &hour {
                                    m.text(hour, TypeRole::Label, c.overlay_quiet_ink);
                                }
                            });
                            return;
                        }
                        if crowded {
                            let width = taffy::Size { width: taffy::prelude::length((room - value - c.tooltip_value_gap).max(first_word)), height: taffy::prelude::auto() };
                            m.boxed(taffy::Style { size: width, flex_shrink: 0.0, ..crate::menu::build::column(0.0) }, |m| m.wrapped(&row.label, role, ink));
                        } else {
                            let label_lead = if icon.is_some() { lead - art_width.unwrap_or_default() - c.tooltip_mark_gap } else { lead };
                            let width = (label_column - label_lead).min(room - value - c.tooltip_value_gap).max(label);
                            let size = taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() };
                            m.boxed(taffy::Style { size, flex_shrink: 0.0, ..crate::menu::build::column(0.0) }, |m| m.label(&row.label, role, ink, false));
                        }
                        m.boxed(taffy::Style { margin: taffy::Rect { left: taffy::prelude::length(c.tooltip_value_gap - c.tooltip_mark_gap), right: taffy::prelude::zero(), top: taffy::prelude::zero(), bottom: taffy::prelude::zero() }, align_items: taffy::AlignItems::FLEX_START, ..crate::menu::build::column(0.0) }, |m| {
                            if let Some(icon) = icon {
                                m.row(c.tooltip_mark_gap, |m| {
                                    value_art(m, icon);
                                    m.text(&text, value_role, value_ink);
                                });
                            } else if let TipValue::WithCount { count, figure } = &row.value {
                                m.row(c.tooltip_mark_gap, |m| {
                                    m.text(count, c.tooltip_font, c.overlay_quiet_ink);
                                    m.text("·", c.tooltip_font, c.overlay_quiet_ink);
                                    m.boxed(taffy::Style {
                                        size: taffy::Size { width: taffy::prelude::length(reading_width), height: taffy::prelude::auto() },
                                        align_items: taffy::AlignItems::FLEX_START,
                                        ..crate::menu::build::column(0.0)
                                    }, |m| m.text(figure, value_role, value_ink));
                                });
                            } else if counts {
                                value_text(m, value_role, value_ink, 1);
                            } else {
                                m.text(&text, value_role, value_ink);
                            }
                            if let Some(hour) = &hour {
                                m.text(hour, TypeRole::Label, c.overlay_quiet_ink);
                            }
                        });
                    });
                }
            });
        });
    });
    if track {
        ctx.data_mut(|data| data.insert_temp(held_key, (hosted.rect.size().max(held), frame_nr, within)));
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
