pub mod calendar;
pub mod picker;

use std::f32::consts::FRAC_PI_2;

use egui::{Color32, CornerRadius, FontId, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, RadiusRole, Tokens, TypeRole};
use widget_core::{TipValue, Tone, Tooltip};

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
    pub align: PopoverAlign,
    pub width: Option<f32>,
    pub min_width: Option<f32>,
    pub max_height: Option<f32>,
    pub expand_in_place: bool,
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
            align: PopoverAlign::End,
            width: None,
            min_width: None,
            max_height: None,
            expand_in_place: false,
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

    pub fn expand_in_place(mut self) -> Self {
        self.expand_in_place = true;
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
    keyboard: bool,
    autofocused: bool,
    offered: Vec<Response>,
    pub escape_consumed: bool,
    pub close_requested: bool,
    pub keep_open: bool,
}

impl PopoverScope {
    pub fn opened(just_opened: bool, keyboard: bool) -> Self {
        Self { just_opened, keyboard, autofocused: false, offered: Vec::new(), escape_consumed: false, close_requested: false, keep_open: false }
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
        egui::Frame::new().fill(self.ink(self.c.tab_track_band)).corner_radius(self.radius(self.c.chip_radius)).inner_margin(Self::margin(self.c.tab_track_pad, self.c.tab_track_pad))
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
    !active(ctx).is_empty() || managed_map(ctx).into_iter().any(|(_, state)| state.open)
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
    let fade_seconds = fade.seconds();
    let opacity = if kit.reduced || fade_seconds <= 0.0 {
        1.0
    } else {
        let elapsed = (now - started_at).max(0.0) as f32;
        if elapsed < fade_seconds {
            ctx.request_repaint();
            fade.progress(elapsed)
        } else {
            1.0
        }
    };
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

pub use chrome_controls::status::{DETAILS, Disclosure, Layout as StatusLayout, Press, Status, Tone as StatusTone};

pub fn reason_tip(response: Response, kit: &Kit, text: &str) -> Response {
    if response.has_focus() && keyboard_led(&response.ctx) {
        let surface = popover_surface(&response.ctx, response.layer_id);
        text_tooltip_in(&response.ctx, kit, response.id.with("reason tip"), text, response.rect, surface, false);
    }
    on_hover_tooltip(response, kit, text, false)
}

pub fn status(ui: &mut Ui, kit: &Kit, id: egui::Id, shown: &Status<'_>, layout: StatusLayout, disclosure: Disclosure) -> Option<Press> {
    let tip = |response: Response, text: &str| reason_tip(response, kit, text);
    let alert = |painter: &egui::Painter, rect: egui::Rect, ink: Color32| icons::paint(painter, rect, Icon::Alert, ink);
    let busy = |ui: &Ui, rect: egui::Rect| turning_arc(ui, kit, rect);
    let hooks = chrome_controls::status::Hooks { tip: &tip, disclosure, reduced: kit.reduced, alert: Some(&alert), busy: Some(&busy), face: chrome_controls::status::Face::Failures };
    chrome_controls::status::status(ui, chrome_controls::status::Theme { chrome: &kit.c, frame: &kit.frame, tokens: &kit.tokens }, id, shown, layout, &hooks)
}

pub fn status_act(press: Option<Press>, shown: &Status<'_>, action: impl FnOnce() -> Option<crate::chrome::Act>) -> Option<crate::chrome::Act> {
    match press? {
        Press::Action => action(),
        Press::Details => shown.details.map(|detail| crate::chrome::Act::ShowDetail(crate::chrome::FailureDetail { title: shown.title.to_owned(), detail: detail.to_owned() })),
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

pub(crate) fn wheel_delta(input: &egui::InputState, line: f32, page: f32) -> egui::Vec2 {
    let mut total = egui::Vec2::ZERO;
    for event in &input.events {
        let egui::Event::MouseWheel { unit, delta, modifiers, phase: egui::TouchPhase::Move } = event else { continue };
        if modifiers.ctrl || modifiers.command {
            continue;
        }
        let size = match unit {
            egui::MouseWheelUnit::Point => 1.0,
            egui::MouseWheelUnit::Line => line,
            egui::MouseWheelUnit::Page => page,
        };
        let delta = if modifiers.shift { egui::vec2(delta.x + delta.y, 0.0) } else { *delta };
        total += delta * size;
    }
    total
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
    let duration = motion.seconds();
    let (opacity, offset_y) = if kit.reduced || duration <= 0.0 {
        (1.0, 0.0)
    } else {
        let elapsed = (now - started_at).max(0.0) as f32;
        if elapsed < duration {
            ctx.request_repaint();
            let eased = motion.progress(elapsed);
            (eased, c.empty_rise_offset * (1.0 - eased))
        } else {
            (1.0, 0.0)
        }
    };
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

#[derive(Clone)]
struct HeldStatus {
    tone: StatusTone,
    title: String,
    quantity: Option<String>,
    action: Option<String>,
    reason: Option<String>,
    details: Option<String>,
}

impl HeldStatus {
    fn of(shown: &Status<'_>) -> Self {
        Self {
            tone: shown.tone,
            title: shown.title.to_owned(),
            quantity: shown.quantity.map(str::to_owned),
            action: shown.action.map(str::to_owned),
            reason: shown.reason.map(str::to_owned),
            details: shown.details.map(str::to_owned),
        }
    }

    fn status(&self) -> Status<'_> {
        Status { tone: self.tone, title: &self.title, quantity: self.quantity.as_deref(), action: self.action.as_deref(), reason: self.reason.as_deref(), details: self.details.as_deref() }
    }
}

pub fn status_over(ctx: &egui::Context, kit: &Kit, id: egui::Id, area: egui::Rect, shown: Option<&Status<'_>>) -> Option<Press> {
    let c = &kit.c;
    let held_key = id.with("status over");
    if let Some(shown) = shown {
        ctx.data_mut(|data| data.insert_temp(held_key, HeldStatus::of(shown)));
    }
    let active = shown.is_some();
    let enter = scene_style::Motion { duration_ms: c.empty_rise_ms, easing: kit.tokens.motion.overlay_in.easing };
    let leave = kit.tokens.motion.overlay_out;
    let time = match (kit.reduced, active) {
        (true, _) => 0.0,
        (false, true) => enter.seconds(),
        (false, false) => leave.seconds(),
    };
    let faded = ctx.animate_bool_with_time(id.with("status over shown"), active, time);
    let held = ctx.data(|data| data.get_temp::<HeldStatus>(held_key));
    let Some(held) = held.filter(|_| faded > 0.0) else {
        ctx.data_mut(|data| data.remove::<HeldStatus>(held_key));
        return None;
    };
    let (opacity, offset_y) = if active && time > 0.0 && faded < 1.0 {
        let eased = enter.progress(faded * time);
        (eased, c.empty_rise_offset * (1.0 - eased))
    } else {
        (faded, 0.0)
    };
    if !area.is_positive() {
        return None;
    }
    let bounds = area.translate(Vec2::new(0.0, offset_y));
    crate::menu::host::notice(ctx, kit, id, bounds, egui::Align2::CENTER_CENTER, opacity, |m| m.status(id.with("status"), &held.status())).inner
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

pub fn bare_empty_state(ui: &mut Ui, kit: &Kit, id: egui::Id, state: &EmptyState<'_>, secondary: Option<(Option<Icon>, &str)>) -> Option<EmptyPress> {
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
    let elapsed = (now - started_at).max(0.0) as f32;
    let (opacity, offset_y) = if kit.reduced || motion.seconds() <= 0.0 || elapsed >= motion.seconds() {
        (1.0, 0.0)
    } else {
        ctx.request_repaint();
        let eased = motion.progress(elapsed);
        (eased, c.empty_rise_offset * (1.0 - eased))
    };
    let area = ui.max_rect();
    let height_key = id.with("empty height");
    let held = ctx.data(|data| data.get_temp::<f32>(height_key)).unwrap_or(0.0);
    let top = f32::midpoint((area.height() - held).max(0.0), 0.0);
    let mut pressed = None;
    let mut used = 0.0;
    ui.scope_builder(egui::UiBuilder::new().max_rect(area).id_salt(id), |ui| {
        ui.multiply_opacity(opacity);
        ui.add_space(top + offset_y);
        let inner = ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (disc, _) = ui.allocate_exact_size(Vec2::splat(c.empty_icon_tile_size), Sense::hover());
            ui.painter().circle_filled(disc.center(), f32::midpoint(disc.width(), 0.0), kit.ink(c.button_hover_band));
            icons::paint(ui.painter(), egui::Rect::from_center_size(disc.center(), Vec2::splat(c.empty_icon_size)), state.icon, kit.ink(c.quiet_ink));
            ui.add_space(c.settings_row_pad_y);
            ui.add(egui::Label::new(kit.text(state.title, c.empty_title_font, c.overlay_ink)).wrap());
            let button = |ui: &mut Ui, kind: Kind, (icon, label): (Option<Icon>, &str)| match icon {
                Some(icon) => button_with_icon(ui, kit, kind, Size::Regular, icon, label),
                None => button(ui, kit, kind, Size::Regular, label),
            };
            if let Some(action) = state.action {
                ui.add_space(c.settings_row_pad_x);
                if button(ui, Kind::Primary, action).clicked() {
                    pressed = Some(EmptyPress::Primary);
                }
            }
            if let Some(action) = secondary {
                ui.add_space(c.popover_gap);
                if button(ui, Kind::Secondary, action).clicked() {
                    pressed = Some(EmptyPress::Secondary);
                }
            }
        });
        used = inner.response.rect.height();
    });
    if (held - used).abs() > 1.0 && used > 0.0 {
        ctx.data_mut(|data| data.insert_temp(height_key, used));
        ctx.request_repaint();
    }
    pressed
}

fn tone_ink(c: &ChromeStyle, tone: Tone) -> ColourRole {
    match tone {
        Tone::Default => c.overlay_ink,
        Tone::Positive => c.positive_ink,
        Tone::Negative => c.negative_ink,
        Tone::Muted => c.overlay_quiet_ink,
    }
}

fn tip_value(c: &ChromeStyle, value: &TipValue, tone: Tone, shared_partial: bool) -> (String, TypeRole, ColourRole) {
    let printed = match value {
        TipValue::Partial { figure, .. } if shared_partial => (figure.clone(), false),
        _ => crate::details::layout::value_text(value),
    };
    match printed {
        (text, true) => (text, c.tooltip_font, c.overlay_quiet_ink),
        (text, false) => (text, if tone == Tone::Muted { c.tooltip_font } else { c.tooltip_value_font }, tone_ink(c, tone)),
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

use widget_core::tooltip::PAIR;
const LIST_ITEM_WORDS: usize = 6;

fn fit_list(text: &str, room: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    let (body, extra) = match text.rsplit_once(" +") {
        Some((body, count)) if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()) => (body, count.parse::<usize>().ok()?),
        _ => (text, 0),
    };
    let items: Vec<&str> = body.split(", ").collect();
    let prose = |item: &str| item.split_whitespace().any(|word| word.eq_ignore_ascii_case("and") || word.eq_ignore_ascii_case("others"));
    if items.len() < 2 || items.iter().any(|item| item.trim().is_empty() || item.split_whitespace().count() > LIST_ITEM_WORDS || prose(item)) || width(text) <= room {
        return None;
    }
    (1..items.len()).rev().map(|keep| format!("{} +{}", items[..keep].join(", "), items.len() - keep + extra)).find(|said| width(said) <= room).or_else(|| Some(format!("{} +{}", items[0], items.len() - 1 + extra)))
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
        let room = within.intersect(viewport.shrink(edge));
        let top = anchor.top().clamp(room.top(), (room.bottom() - size.y).max(room.top()));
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
    let room = body.intersect(viewport.shrink(edge));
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
    } else {
        below.min(room.bottom() - size.y).max(room.top())
    };
    egui::pos2(x, y)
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
    let mut lines = tip.summary_listed(c.tooltip_rows_count as usize, c.tooltip_list_count as usize);
    lines.retain(|row| !row.label.trim().is_empty() || !row.value.printed().0.trim().is_empty() || tip.row_hour(row).is_some());
    let partial = |row: &widget_core::TipRow| matches!(&row.value, TipValue::Partial { reason, .. } if reason.short().is_none());
    let shared_partial = lines.iter().filter(|row| partial(row)).count() > 1;
    let parts = lines.iter().filter(|row| partial(row)).map(|row| row.label.as_str()).filter(|label| !label.is_empty()).collect::<Vec<_>>().join(", ");
    let state = shared_partial.then(|| format!("{} \u{b7} {parts}", widget_core::tooltip::State::Partial.words()));
    let note = tip.shown_note().filter(|_| lines.is_empty());
    let pictures = tip.art.iter().chain(&tip.pair_art).filter(|_| !tip.title_seen);
    let count = pictures.clone().count();
    let bare = lines.is_empty() && count == 0 && tip.keys.is_none() && sub.is_none() && hour_line.is_none() && note.is_none();
    let plain = bare && tip.click.is_none();
    if plain && title.trim().is_empty() {
        return;
    }
    if let Some(click) = tip.click.filter(|_| bare) {
        if matches!(click, widget_core::tooltip::Click::Hide | widget_core::tooltip::Click::Show) {
            let plate = egui::LayerId::new(egui::Order::Middle, id.with("legend plate"));
            let rounding = kit.tokens.radius.get(c.chip_radius);
            ctx.layer_painter(plate).rect_filled(anchor.expand(c.tooltip_mark_gap), rounding, kit.ink(c.row_hover_band));
        }
        let said = if title.is_empty() { format!("{} \u{b7} {}", widget_core::tooltip::CLICK, click.words()) } else { format!("{title} \u{b7} {}", click.words()) };
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        text_tooltip_placed(ctx, kit, id, &said, true, |size| card_origin(c, pointer, anchor, within, kit.bar, size, viewport, outside));
        return;
    }
    let title_role = if plain { TypeRole::Label } else { c.tooltip_title_font };
    let padding = if plain { Vec2::new(c.text_tooltip_pad_x, c.text_tooltip_pad_y) } else { Vec2::new(c.tooltip_pad_x, c.tooltip_pad_y) };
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
        min_width: if lines.is_empty() { 0.0 } else { c.tooltip_min_width.max(held.x).min(room.width()) },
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
            let above_axis = anchor.bottom() - size.y.max(held.y);
            origin.y = origin.y.min(above_axis.max(viewport.top() + c.text_tooltip_edge));
        }
        origin
    };
    let measure = crate::menu::measure(ctx);
    let natural = |text: &str, role: TypeRole| measure.width(text, &on.tokens.type_scale.get(role)).ceil();
    let pair_line = match (&tip.art, &tip.pair_art, title.split_once(PAIR)) {
        (Some(_), Some(_), Some((a, b))) => natural(a, title_role) + natural(PAIR.trim(), title_role) + natural(b, title_role) + c.tooltip_row_flag_width * 2.0 + c.tooltip_head_gap * 4.0 + padding.x * 2.0,
        _ => 0.0,
    };
    let row_pairs = lines
        .iter()
        .filter(|row| !matches!(&row.value, TipValue::Text(said) if said.contains(PAIR)))
        .filter_map(|row| match (&row.art, &row.pair_art, row.label.split_once(PAIR)) {
            (Some(_), Some(_), Some((a, b))) => {
                let role = if row.strong { c.tooltip_value_font } else { c.tooltip_font };
                let (text, value_role, _) = tip_value(c, &row.value, row.tone, shared_partial);
                let indent = if row.indent { c.tooltip_swatch_size + c.tooltip_mark_gap } else { 0.0 };
                let value = if text.is_empty() { 0.0 } else { c.tooltip_value_gap + natural(&text, value_role) };
                Some(indent + natural(a, role) + natural(PAIR.trim(), role) + natural(b, role) + c.tooltip_row_flag_width * 2.0 + c.tooltip_mark_gap * 4.0 + value + padding.x * 2.0)
            }
            _ => None,
        })
        .fold(0.0, f32::max);
    let outer = c.tooltip_max_width.max(pair_line).max(row_pairs).min(viewport.width() - c.popover_edge - c.popover_edge);
    let inner = (outer - padding.x - padding.x).max(0.0);
    let keyed = tip.keys.as_deref().and_then(|text| text.parse::<app_state::keys::Chord>().ok()).map_or(0.0, |chord| {
        let caps = chrome_controls::metrics::keycap(c, chrome_controls::Density::Menu);
        let parts = chord.parts();
        c.tooltip_head_gap + parts.iter().map(|part| (natural(part, caps.font) + caps.pad_x + caps.pad_x).max(caps.min_width)).sum::<f32>() + caps.gap * parts.len().saturating_sub(1) as f32
    });
    let subtitles = [sub.as_deref(), hour_line.as_deref(), state.as_deref()];
    let headed = !title.is_empty() || count > 0 || subtitles.iter().any(Option::is_some);
    let named = subtitles.iter().flatten().map(|line| natural(line, TypeRole::Label)).fold(natural(&title, title_role) + keyed, f32::max);
    let (art_width, art_height) = if count > 1 { (c.tooltip_row_flag_width, c.tooltip_row_flag_height) } else { (c.tooltip_flag_width, c.tooltip_flag_height) };
    let flags = count as f32 * (art_width + c.tooltip_head_gap);
    let head = named.min((inner - flags).max(0.0));
    let pair = match (&tip.art, &tip.pair_art, title.split_once(PAIR)) {
        (Some(from), Some(to), Some((a, b))) if tip.keys.is_none() => {
            let line = natural(a, title_role) + natural(PAIR.trim(), title_role) + natural(b, title_role) + art_width + art_width + c.tooltip_head_gap * 4.0;
            Some((from.clone(), a, to.clone(), b, line <= inner))
        }
        _ => None,
    };
    if tip.click.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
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
                        m.text(PAIR.trim(), title_role, c.overlay_quiet_ink);
                        m.flag(to.clone(), art_width, art_height);
                        m.text(b, title_role, c.overlay_ink);
                    });
                } else {
                    let arrow = natural(PAIR.trim(), title_role) + c.tooltip_head_gap;
                    m.row(c.tooltip_head_gap, |m| {
                        m.space_x(arrow);
                        m.flag(from.clone(), art_width, art_height);
                        name(m, a, arrow + art_width + c.tooltip_head_gap * 2.0);
                    });
                    m.row(c.tooltip_head_gap, |m| {
                        m.text(PAIR.trim(), title_role, c.overlay_quiet_ink);
                        m.flag(to.clone(), art_width, art_height);
                        name(m, b, arrow + art_width + c.tooltip_head_gap * 2.0);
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
                m.space(c.tooltip_rule_above);
                m.add(taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.control_stroke) }, flex_shrink: 0.0, ..Default::default() }, crate::menu::Kind::Rule);
                m.space(c.tooltip_rule_below);
            }
            m.column(c.tooltip_row_gap, |m| {
                for row in &lines {
                    if row.divider {
                        m.space(c.tooltip_mark_gap);
                        m.add(taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.control_stroke) }, flex_shrink: 0.0, ..Default::default() }, crate::menu::Kind::Rule);
                        m.space(c.tooltip_mark_gap);
                    }
                    crate::missing::met_value(&row.label, &row.value, row.hour.or(tip.hour));
                    let (role, ink) = if row.strong { (c.tooltip_value_font, c.overlay_ink) } else { (c.tooltip_font, c.overlay_quiet_ink) };
                    let (text, value_role, value_ink) = tip_value(c, &row.value, row.tone, shared_partial);
                    let pair_value = match (&row.art, &row.pair_art, &row.value) {
                        (Some(from), Some(to), TipValue::Text(said)) => said.split_once(PAIR).map(|(a, b)| (from.clone(), a.to_owned(), to.clone(), b.to_owned())),
                        _ => None,
                    };
                    if let Some((from, a, to, b)) = &pair_value {
                        let (fw, fh) = (c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                        let room = (inner - if row.indent { c.tooltip_swatch_size + c.tooltip_mark_gap } else { 0.0 }).max(0.0);
                        let pair_w = fw + fw + natural(a, value_role) + natural(PAIR.trim(), value_role) + natural(b, value_role) + c.tooltip_mark_gap * 4.0;
                        let one_line = row.label.is_empty() || natural(&row.label, role) + c.tooltip_value_gap + pair_w <= room;
                        let pair_line = |m: &mut crate::menu::build::Menu<'_>| {
                            m.row(c.tooltip_mark_gap, |m| {
                                m.flag(from.clone(), fw, fh);
                                m.text(a, value_role, value_ink);
                                m.text(PAIR.trim(), value_role, c.overlay_quiet_ink);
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
                                    m.boxed(taffy::Style { flex_grow: 1.0, ..crate::menu::build::column(0.0) }, |m| m.label(&row.label, role, ink, false));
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
                    let pair_label = match (&row.art, &row.pair_art, row.label.split_once(PAIR)) {
                        (Some(from), Some(to), Some((a, b))) => {
                            let (fw, fh) = (c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                            let room = (inner - if row.indent { c.tooltip_swatch_size + c.tooltip_mark_gap } else { 0.0 }).max(0.0);
                            let width = fw + fw + natural(a, role) + natural(PAIR.trim(), role) + natural(b, role) + c.tooltip_mark_gap * 4.0;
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
                                m.text(PAIR.trim(), role, c.overlay_quiet_ink);
                                m.flag(to.clone(), *fw, *fh);
                                m.text(b, role, ink);
                            });
                        };
                        let value = |m: &mut crate::menu::build::Menu<'_>| {
                            if !text.is_empty() {
                                m.lines(&text, value_role, value_ink, c.tooltip_value_lines_count as usize);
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
                                m.boxed(taffy::Style { flex_grow: 1.0, ..crate::menu::build::column(0.0) }, pair_line);
                                m.boxed(taffy::Style { margin: taffy::Rect { left: taffy::prelude::length(c.tooltip_value_gap - c.tooltip_mark_gap), right: taffy::prelude::zero(), top: taffy::prelude::zero(), bottom: taffy::prelude::zero() }, align_items: taffy::AlignItems::FLEX_END, ..crate::menu::build::column(0.0) }, value);
                            } else {
                                m.column(0.0, |m| {
                                    pair_line(m);
                                    value(m);
                                });
                            }
                        });
                        continue;
                    }
                    let text = match &row.value {
                        TipValue::Text(_) => fit_list(&text, (inner - c.tooltip_swatch_size - c.tooltip_mark_gap).max(0.0), |said| natural(said, value_role)).unwrap_or(text),
                        _ => text,
                    };
                    let lead: f32 = [row.indent.then_some(c.tooltip_swatch_size), row.swatch.map(|_| c.tooltip_swatch_size), row.art.as_ref().map(|_| c.tooltip_row_flag_width)].into_iter().flatten().map(|width| width + c.tooltip_mark_gap).sum();
                    m.row(c.tooltip_mark_gap, |m| {
                        if row.indent {
                            m.space_x(c.tooltip_swatch_size);
                        }
                        if let Some(sample) = row.swatch {
                            m.swatch(sample, c.tooltip_swatch_size, c.tooltip_swatch_radius);
                        }
                        if let Some(art) = &row.art {
                            m.flag(art.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height);
                        }
                        let label = natural(&row.label, role);
                        if text.is_empty() && tip.row_hour(row).is_none() {
                            let width = label.min((inner - lead).max(0.0));
                            m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| m.wrapped(&row.label, role, ink));
                            return;
                        }
                        let room = (inner - lead).max(0.0);
                        let value = natural(&text, value_role);
                        let hour = tip.row_hour(row).map(widget_core::date::format_date_time);
                        let crowded = label + value > room - c.tooltip_value_gap;
                        let first_word = row.label.split_whitespace().next().map_or(0.0, |word| natural(word, role));
                        let beside = !row.label.is_empty() && value + c.tooltip_value_gap + first_word <= room;
                        if row.label.is_empty() || (crowded && !beside) {
                            let width = label.max(value).max(hour.as_deref().map_or(0.0, |hour| natural(hour, TypeRole::Label))).min(room);
                            m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| {
                                if !row.label.is_empty() {
                                    m.label(&row.label, role, ink, false);
                                }
                                m.lines(&text, value_role, value_ink, c.tooltip_value_lines_count as usize);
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
                            let kept = taffy::Size { width: taffy::prelude::length(label), height: taffy::prelude::auto() };
                            m.boxed(taffy::Style { flex_grow: 1.0, flex_shrink: 1.0, min_size: kept, ..crate::menu::build::column(0.0) }, |m| m.label(&row.label, role, ink, false));
                        }
                        m.boxed(taffy::Style { margin: taffy::Rect { left: taffy::prelude::length(c.tooltip_value_gap - c.tooltip_mark_gap), right: taffy::prelude::zero(), top: taffy::prelude::zero(), bottom: taffy::prelude::zero() }, align_items: taffy::AlignItems::FLEX_END, ..crate::menu::build::column(0.0) }, |m| {
                            m.text(&text, value_role, value_ink);
                            if let Some(hour) = &hour {
                                m.text(hour, TypeRole::Label, c.overlay_quiet_ink);
                            }
                        });
                    });
                }
            });
            if let Some(note) = &note {
                m.space(c.tooltip_row_gap);
                let width = note.lines().map(|line| natural(line, TypeRole::Label)).fold(0.0, f32::max).min(inner);
                m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(width), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| m.wrapped(note, TypeRole::Label, c.overlay_quiet_ink));
            }
            if let Some(click) = tip.click {
                m.space(c.tooltip_rule_above);
                m.add(taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(c.control_stroke) }, flex_shrink: 0.0, ..Default::default() }, crate::menu::Kind::Rule);
                m.space(c.tooltip_rule_below);
                m.row(c.tooltip_value_gap, |m| {
                    m.boxed(taffy::Style { flex_grow: 1.0, ..crate::menu::build::column(0.0) }, |m| m.text(widget_core::tooltip::CLICK, TypeRole::Label, c.overlay_quiet_ink));
                    m.text(click.words(), TypeRole::Label, c.overlay_ink);
                });
            }
        });
    });
    if track {
        ctx.data_mut(|data| data.insert_temp(held_key, (hosted.rect.size().max(held), frame_nr, within)));
    }
}

pub fn tooltip_scene(cx: &widget_core::Ctx<'_>, tip: &Tooltip, pointer: Option<(f32, f32)>, size: (u32, u32)) -> scene_marks::Build {
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::style::fonts());
    let style = crate::style::egui_style(cx.tokens, cx.styles, false);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.set_style_of(theme, style.clone());
    }
    let kit = Kit::new(cx.tokens, cx.styles, false);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(size.0 as f32, size.1 as f32));
    let anchor = egui::Rect::from_min_max(egui::pos2(tip.anchor.x0, tip.anchor.y0), egui::pos2(tip.anchor.x1, tip.anchor.y1));
    for frame in 0..4 {
        let events = pointer.map(|(x, y)| egui::Event::PointerMoved(egui::pos2(x, y))).into_iter().collect();
        let mut raw = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), events, ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.0);
        let _ = ctx.run_ui(raw, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("look tooltip"), tip, anchor, screen, pointer.map(|(x, y)| egui::pos2(x, y))));
    }
    let painter = crate::menu::paint::Painter { cx, c: &kit.c, frame: &kit.frame, s: 1.0 };
    painter.build(&crate::menu::sheets(&ctx), &crate::spotlight::Overlay::default(), &[], scene_marks::Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32)).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_style::{Mode, Scale, Theme};

    fn text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::epaint::TextShape> {
        let mut out = Vec::new();
        for clipped in shapes {
            collect_text(&clipped.shape, &mut out);
        }
        out
    }

    fn collect_text(shape: &egui::Shape, out: &mut Vec<egui::epaint::TextShape>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.clone()),
            egui::Shape::Vec(list) => {
                for item in list {
                    collect_text(item, out);
                }
            }
            _ => {}
        }
    }

    fn rect_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::epaint::RectShape> {
        let mut out = Vec::new();
        for clipped in shapes {
            collect_rects(&clipped.shape, &mut out);
        }
        out
    }

    fn collect_rects(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
        match shape {
            egui::Shape::Rect(rect) => out.push(rect.clone()),
            egui::Shape::Vec(list) => {
                for item in list {
                    collect_rects(item, out);
                }
            }
            _ => {}
        }
    }

    fn wght_of(format: &egui::TextFormat) -> Option<f32> {
        format
            .coords
            .as_ref()
            .iter()
            .rev()
            .find(|(tag, _)| tag.into_bytes() == *b"wght")
            .map(|(_, value)| *value)
    }

    #[test]
    fn popover_placement_aligns_flips_and_clamps_to_viewport() {
        let styles = FamilyStyles::at(Scale::ONE);
        let c = &styles.chrome;
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(500.0, 100.0), egui::vec2(80.0, 24.0)));
        let end = popover_placement(c, anchor, egui::vec2(300.0, 200.0), viewport, PopoverAlign::End);
        assert_eq!(end, egui::pos2(280.0, 130.0));
        let start = popover_placement(c, anchor, egui::vec2(300.0, 200.0), viewport, PopoverAlign::Start);
        assert_eq!(start, egui::pos2(500.0, 130.0));
        let bottom_anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(500.0, 720.0), egui::vec2(80.0, 24.0)));
        let flipped = popover_placement(c, bottom_anchor, egui::vec2(300.0, 200.0), viewport, PopoverAlign::End);
        assert_eq!(flipped, egui::pos2(280.0, 514.0));
        let left_anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(20.0, 100.0), egui::vec2(40.0, 24.0)));
        let clamped_left = popover_placement(c, left_anchor, egui::vec2(300.0, 200.0), viewport, PopoverAlign::End);
        assert_eq!(clamped_left.x, 12.0);
        let right_anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(1220.0, 100.0), egui::vec2(40.0, 24.0)));
        let clamped_right = popover_placement(c, right_anchor, egui::vec2(300.0, 200.0), viewport, PopoverAlign::Start);
        assert_eq!(clamped_right.x, 968.0);
        let beside_anchor = bottom_anchor.with_aside(600.0);
        let beside = popover_placement(c, beside_anchor, egui::vec2(300.0, 200.0), viewport, PopoverAlign::End);
        assert_eq!(beside, egui::pos2(606.0, 588.0));
    }

    #[test]
    fn a_tooltip_inside_a_popover_sits_beside_it_on_the_side_with_room_and_covers_none_of_it() {
        let styles = FamilyStyles::at(Scale::ONE);
        let c = &styles.chrome;
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let size = egui::vec2(210.0, 26.0);
        let tip = |origin: egui::Pos2| egui::Rect::from_min_size(origin, size);
        let anchor = egui::Rect::from_min_size(egui::pos2(500.0, 100.0), egui::vec2(80.0, 24.0));
        assert_eq!(tooltip_origin(c, anchor, None, size, viewport), egui::pos2(435.0, 124.0 + c.popover_gap), "outside a popover a tooltip sits below its control");
        let low = anchor.translate(egui::vec2(0.0, 860.0));
        assert_eq!(tooltip_origin(c, low, None, size, viewport).y, low.top() - c.popover_gap - size.y, "and above it when there is no room below");
        let popover = egui::Rect::from_min_max(egui::pos2(808.0, 494.0), egui::pos2(1105.0, 612.0));
        let tab = egui::Rect::from_min_max(egui::pos2(1018.0, 508.0), egui::pos2(1091.0, 534.0));
        let to_label = egui::Rect::from_min_max(egui::pos2(960.0, 547.0), egui::pos2(978.0, 561.0));
        let beside = tip(tooltip_origin(c, tab, Some(popover), size, viewport));
        assert!(!beside.intersects(popover) && !beside.intersects(to_label), "a tab's tooltip covers neither the menu nor its next row's label: {beside:?}");
        assert_eq!((beside.left(), beside.center().y), (popover.right() + c.popover_gap, tab.center().y), "it sits right of the menu, level with the tab");
        let edge = popover.translate(egui::vec2(1600.0 - popover.right() - 8.0, 0.0));
        let tab_at_edge = tab.translate(egui::vec2(edge.right() - popover.right(), 0.0));
        let left = tip(tooltip_origin(c, tab_at_edge, Some(edge), size, viewport));
        assert_eq!(left.right(), edge.left() - c.popover_gap, "with no room on the right it takes the left");
        assert!(!left.intersects(edge));
    }

    #[test]
    fn control_hints_and_data_cards_keep_the_same_distance_from_every_viewport_edge() {
        let styles = FamilyStyles::at(Scale::ONE);
        let c = &styles.chrome;
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let size = egui::vec2(210.0, 26.0);
        let edge = c.text_tooltip_edge;
        for anchor in [egui::Rect::from_min_size(egui::pos2(2.0, 2.0), egui::vec2(20.0, 20.0)), egui::Rect::from_min_size(egui::pos2(1590.0, 980.0), egui::vec2(8.0, 18.0))] {
            for origin in [tooltip_origin(c, anchor, None, size, viewport), card_origin(c, None, anchor, viewport, 0.0, size, viewport, true)] {
                let shown = egui::Rect::from_min_size(origin, size);
                assert!(shown.left() >= edge && shown.right() <= viewport.right() - edge && shown.top() >= edge && shown.bottom() <= viewport.bottom() - edge, "{anchor:?} puts {shown:?} inside the shared edge");
            }
        }
    }

    #[test]
    fn a_card_sits_beside_its_widget_level_with_its_row_on_the_side_with_room_and_covers_none_of_the_widget() {
        let styles = FamilyStyles::at(Scale::ONE);
        let c = &styles.chrome;
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let band = 44.0;
        let size = egui::vec2(240.0, 120.0);
        let gap = c.popover_gap;
        let place = |anchor: egui::Rect, within: egui::Rect| egui::Rect::from_min_size(card_origin(c, Some(anchor.left_center() + egui::vec2(20.0, 0.0)), anchor, within, band, size, viewport, true), size);
        let left = egui::Rect::from_min_max(egui::pos2(20.0, 100.0), egui::pos2(520.0, 500.0));
        let row = egui::Rect::from_min_max(egui::pos2(20.0, 300.0), egui::pos2(520.0, 322.0));
        let after = place(row, left);
        assert_eq!(after.min, egui::pos2(left.right() + gap, row.top()), "a row's card sits after its widget, level with the row");
        assert!(!after.intersects(left), "and covers none of its own widget's data");
        let right = left.translate(egui::vec2(viewport.right() - left.right() - 20.0, 0.0));
        let before = place(row.translate(egui::vec2(right.left() - left.left(), 0.0)), right);
        assert_eq!(before.right(), right.left() - gap, "with no room after the widget the card takes the side before it");
        let column = egui::Rect::from_min_max(egui::pos2(300.0, 160.0), egui::pos2(301.0, 480.0));
        let chart = place(column, left);
        assert!(!chart.intersects(left) && chart.top() == column.top(), "a chart's card sits beside the plot from the column's top, clear of every series: {chart:?}");
        let low = egui::Rect::from_min_max(egui::pos2(20.0, 960.0), egui::pos2(520.0, 982.0));
        assert!(place(low, left).bottom() <= viewport.bottom() - c.text_tooltip_edge, "a card near the window's foot rises to stay inside the window");
        let whole = viewport.shrink(4.0);
        let inside = place(row, whole);
        assert!(whole.contains_rect(inside), "a widget as wide as the window keeps its card inside it: {inside:?}");
    }

    #[test]
    fn a_row_card_sits_beside_the_rows_drawn_end_or_below_it_inside_the_widget_and_never_over_its_header() {
        let styles = FamilyStyles::at(Scale::ONE);
        let c = &styles.chrome;
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let (within, band) = (egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(900.0, 700.0)), 44.0);
        let header = egui::Rect::from_min_max(within.min, egui::pos2(within.right(), within.top() + band));
        let size = egui::vec2(240.0, 120.0);
        let gap = c.popover_gap;
        let card = |anchor: egui::Rect, within: egui::Rect| {
            let shown = egui::Rect::from_min_size(card_origin(c, Some(anchor.left_center() + egui::vec2(20.0, 0.0)), anchor, within, band, size, viewport, false), size);
            assert!(!shown.intersects(anchor) && !shown.intersects(header), "{shown:?} covers its own row {anchor:?} or the header");
            shown
        };
        let run = egui::Rect::from_min_max(egui::pos2(200.0, 300.0), egui::pos2(400.0, 322.0));
        let beside = card(run, within);
        assert_eq!(beside.min, egui::pos2(run.right() + gap, run.top()), "a run with room after it takes the card beside its drawn end, level with it");
        assert!(within.contains_rect(beside));
        let late = egui::Rect::from_min_max(egui::pos2(600.0, 300.0), egui::pos2(900.0, 322.0));
        assert_eq!(card(late, within).right(), late.left() - gap, "with no room after it the card takes the side before it");
        let first = egui::Rect::from_min_max(egui::pos2(100.0, 150.0), egui::pos2(900.0, 172.0));
        let under = card(first, within);
        assert_eq!(under.top(), first.bottom() + gap, "a row as wide as the widget takes the card below it, never up over the header");
        assert!(within.contains_rect(under));
        let last = egui::Rect::from_min_max(egui::pos2(100.0, 650.0), egui::pos2(900.0, 672.0));
        let over = card(last, within);
        assert_eq!(over.bottom(), last.top() - gap, "a row near the foot takes it above, inside the widget");
        let short = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(900.0, 300.0));
        let row = egui::Rect::from_min_max(egui::pos2(100.0, 180.0), egui::pos2(900.0, 202.0));
        let capped = egui::vec2(240.0, short.bottom() - row.bottom() - gap);
        let shown = egui::Rect::from_min_size(card_origin(c, Some(row.left_center()), row, short, band, capped, viewport, false), capped);
        assert!(short.contains_rect(shown) && !shown.intersects(row), "a card capped to the room below its row sits there, inside the widget: {shown:?}");
    }

    #[test]
    fn a_long_value_reads_under_its_label_at_the_cards_width_and_a_short_one_stays_beside_it() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let anchor = egui::Rect::from_min_size(egui::pos2(100.0, 300.0), egui::vec2(600.0, 30.0));
        let story = "After a long and concerted effort to improve cooperation and compliance between our occupation forces and local civilian authorities, we are now ready to put control of the Kingdom of Morocco back into the hands of a local government.";
        let rows = vec![widget_core::TipRow::new("Country", TipValue::Figure("Nationalist Spain".into())), widget_core::TipRow::new("Description", TipValue::Text(story.into())), widget_core::TipRow::new("", TipValue::Text("Since 1 Jan 1936".into()))];
        let tip = Tooltip::new("The Provisional Government of the Kingdom of Morocco", None, rows, scene_marks::Rect::new(100.0, 300.0, 700.0, 330.0));
        for frame in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("story card"), &tip, anchor, screen, Some(egui::pos2(300.0, 315.0))));
            out.textures_delta.clear();
        }
        let sheet = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("story card")).expect("the card is drawn");
        let placed = |words: &str| sheet.laid.items.iter().find(|placed| matches!(&placed.kind, crate::menu::Kind::Text { text, .. } if text == words)).unwrap_or_else(|| panic!("{words} is laid out"));
        let (country, spain) = (placed("Country"), placed("Nationalist Spain"));
        assert!(spain.rect.x0 > country.rect.x1 && (spain.rect.y0 - country.rect.y0).abs() < 1.0, "a value that fits stays beside its label: {:?} {:?}", country.rect, spain.rect);
        let (label, value) = (placed("Description"), placed(story));
        assert_eq!(value.rect.x0, label.rect.x0, "a long value starts under its label, read left to right");
        assert!(value.rect.y0 >= label.rect.y1 - 0.5, "and below it: {:?} {:?}", label.rect, value.rect);
        assert!(matches!(value.kind, crate::menu::Kind::Text { lines: crate::menu::Lines::Wrap(most), .. } if most == styles.chrome.tooltip_value_lines_count as usize), "a long value stops at the card's line cap");
        let inner = styles.chrome.tooltip_max_width - styles.chrome.tooltip_pad_x - styles.chrome.tooltip_pad_x;
        assert!((value.rect.width() - inner).abs() < 1.0, "and takes the card's whole width: {:?}", value.rect);
        assert_eq!(placed("Since 1 Jan 1936").rect.x0, label.rect.x0, "a value with no label of its own starts at the card's edge");
    }

    #[test]
    fn a_pair_reads_on_one_line_with_its_flags_and_a_short_value_never_leaves_its_label() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let within = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(400.0, 600.0));
        let anchor = egui::Rect::from_min_max(egui::pos2(100.0, 300.0), egui::pos2(400.0, 322.0));
        let flag = |tag: &str| widget_core::Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
        let long = "Political Advisor Spending Over The Whole Of The Shown Month";
        let rows = vec![widget_core::TipRow::new(long, TipValue::Figure("450".into()))];
        let tip = Tooltip::new("United States \u{2192} Imperial Japan", Some(100), rows, scene_marks::Rect::new(100.0, 300.0, 400.0, 322.0)).pictures(Some(&flag("USA")), Some(&flag("JAP")));
        for frame in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("pair card"), &tip, anchor, within, Some(egui::pos2(200.0, 310.0))));
            out.textures_delta.clear();
        }
        let sheet = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("pair card")).expect("the card is drawn");
        let placed = |words: &str| sheet.laid.items.iter().find(|placed| matches!(&placed.kind, crate::menu::Kind::Text { text, .. } if text == words)).unwrap_or_else(|| panic!("{words} is laid out"));
        let (from, to) = (placed("United States"), placed("Imperial Japan"));
        assert!((from.rect.y0 - to.rect.y0).abs() < 1.0 && to.rect.x0 > from.rect.x1, "a pair is one line, each name after its own flag: {:?} {:?}", from.rect, to.rect);
        let flags: Vec<_> = sheet.laid.items.iter().filter(|placed| matches!(placed.kind, crate::menu::Kind::Art { .. })).collect();
        assert!(flags.len() == 2 && flags[0].rect.x1 <= from.rect.x0 && flags[1].rect.x1 <= to.rect.x0 && flags[1].rect.x0 >= from.rect.x1, "and each flag stands before its name");
        let (label, value) = (placed(long), placed("450"));
        assert!(value.rect.y0 < label.rect.y1 && value.rect.x0 > label.rect.x0, "a long label wraps beside its short value rather than leaving it orphaned on the next line: {:?} {:?}", label.rect, value.rect);
        assert!(sheet.origin.0 >= within.right(), "and the card sits beside its widget, clear of its rows");

        let mut sunk = widget_core::TipRow::new("Sunk By \u{2192} Owner", TipValue::Text("United Kingdom \u{2192} Greater Italy".into())).art(Some(flag("ENG")));
        sunk.pair_art = Some(flag("ITA"));
        let ships = widget_core::TipRow::new("Designs", TipValue::Text("Electrolux SMLE-CAR, Nambu Type 100/40 Kai C, Infantry Equipment II, Owen Gun, Sten Gun, Other designs".into()));
        let seen = Tooltip { title_seen: true, ..Tooltip::new("RSmg Serpente", None, vec![sunk, ships], scene_marks::Rect::new(100.0, 300.0, 400.0, 322.0)).art(Some(flag("ITA"))) };
        for frame in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("seen card"), &seen, anchor, within, Some(egui::pos2(200.0, 310.0))));
            out.textures_delta.clear();
        }
        let sheet = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("seen card")).expect("the card is drawn");
        let texts: Vec<&str> = sheet.laid.items.iter().filter_map(|placed| match &placed.kind { crate::menu::Kind::Text { text, .. } => Some(text.as_str()), _ => None }).collect();
        assert!(!texts.contains(&"RSmg Serpente"), "a heading its row shows whole is not drawn again: {texts:?}");
        let placed = |words: &str| sheet.laid.items.iter().find(|placed| matches!(&placed.kind, crate::menu::Kind::Text { text, .. } if text == words)).unwrap_or_else(|| panic!("{words} is laid out: {texts:?}"));
        let (from, to) = (placed("United Kingdom"), placed("Greater Italy"));
        assert!((from.rect.y0 - to.rect.y0).abs() < 1.0, "a pair in a row reads on one line: {:?} {:?}", from.rect, to.rect);
        assert_eq!(sheet.laid.items.iter().filter(|placed| matches!(placed.kind, crate::menu::Kind::Art { .. })).count(), 2, "with a flag before each name, and no heading flag");
        let list = texts.iter().find(|text| text.starts_with("Electrolux")).expect("the list is drawn");
        assert!(list.contains(" +") && !list.contains("Other designs"), "a list too long for one line names what fits and counts the rest: {list}");

        let mut back = widget_core::TipRow::new("Protektorat B\u{f6}hmen-M\u{e4}hren \u{2192} United States", TipValue::Figure("17,351".into())).art(Some(flag("BOH")));
        back.pair_art = Some(flag("USA"));
        let reverse = Tooltip::new("United States \u{2192} Protektorat B\u{f6}hmen-M\u{e4}hren", Some(100), vec![widget_core::TipRow::new("Casualties", TipValue::Figure("73,653".into())), back], scene_marks::Rect::new(100.0, 300.0, 400.0, 322.0));
        for frame in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("reverse card"), &reverse, anchor, within, Some(egui::pos2(200.0, 310.0))));
            out.textures_delta.clear();
        }
        let sheet = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("reverse card")).expect("the card is drawn");
        let placed = |words: &str| sheet.laid.items.iter().find(|placed| matches!(&placed.kind, crate::menu::Kind::Text { text, .. } if text == words)).unwrap_or_else(|| panic!("{words} is laid out"));
        let (from, to, value) = (placed("Protektorat B\u{f6}hmen-M\u{e4}hren"), placed("United States"), placed("17,351"));
        assert!((from.rect.y0 - to.rect.y0).abs() < 1.0 && to.rect.x0 > from.rect.x1 && value.rect.x0 > to.rect.x1 && (value.rect.y0 - to.rect.y0).abs() < 2.0, "a pair that labels a row reads on one line before its value: {:?} {:?} {:?}", from.rect, to.rect, value.rect);
        let flags: Vec<_> = sheet.laid.items.iter().filter(|placed| matches!(placed.kind, crate::menu::Kind::Art { .. })).collect();
        assert!(flags.len() == 2 && flags[0].rect.x1 <= from.rect.x0 && flags[1].rect.x1 <= to.rect.x0 && flags[1].rect.x0 >= from.rect.x1, "with a flag before each name: {flags:?}");
    }

    #[test]
    fn a_card_with_nothing_left_to_say_draws_no_bubble() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let anchor = egui::Rect::from_min_size(egui::pos2(200.0, 300.0), egui::vec2(300.0, 30.0));
        let at = scene_marks::Rect::new(200.0, 300.0, 500.0, 330.0);
        let blank = widget_core::TipRow::new("", TipValue::Text(String::new()));
        for (name, tip) in [("untitled", Tooltip::new("", None, vec![blank], at)), ("seen", Tooltip { title_seen: true, ..Tooltip::new("North Sea", None, Vec::new(), at) })] {
            for frame in 0..3 {
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new(name), &tip, anchor, screen, Some(egui::pos2(260.0, 315.0))));
                out.textures_delta.clear();
            }
            assert!(crate::menu::sheets(&ctx).iter().all(|sheet| sheet.id != egui::Id::new(name)), "{name}: a card with nothing to say draws no bubble, only the row's hover band");
        }
    }

    #[test]
    fn a_shown_hover_card_or_text_tooltip_is_not_an_open_popover_so_the_pointer_still_reaches_the_widget_beneath() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let anchor = egui::Rect::from_min_size(egui::pos2(200.0, 300.0), egui::vec2(300.0, 30.0));
        let tip = Tooltip::new("Trickster", None, vec![widget_core::TipRow::new("Reconnaissance", TipValue::Figure("+25.0%".into()))], scene_marks::Rect::new(200.0, 300.0, 500.0, 330.0));
        for frame in 0..3 {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), events: vec![egui::Event::PointerMoved(egui::pos2(260.0, 315.0))], ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                tooltip(ui.ctx(), &kit, egui::Id::new("hover card"), &tip, anchor, screen, Some(egui::pos2(260.0, 315.0)));
                text_tooltip(ui.ctx(), &kit, egui::Id::new("text tooltip"), "Fold", anchor, false);
            });
            out.textures_delta.clear();
        }
        assert!(!crate::menu::sheets(&ctx).is_empty(), "the hover card is drawn");
        assert!(!any_popover_open(&ctx), "a hover card or tooltip takes no pointer, so it must not route the next move away from the widgets");

        let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            record_active_popover(ui.ctx(), egui::Id::new("widget settings"), true);
            tooltip(ui.ctx(), &kit, egui::Id::new("hover card"), &tip, anchor, screen, Some(egui::pos2(260.0, 315.0)));
        });
        out.textures_delta.clear();
        assert!(crate::menu::sheets(&ctx).is_empty(), "opening a menu dismisses the widget card under the stationary pointer");
    }

    #[test]
    fn a_hover_card_says_a_missing_value_in_words_on_its_row_and_draws_no_reason_sentence() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let anchor = egui::Rect::from_min_size(egui::pos2(100.0, 300.0), egui::vec2(600.0, 30.0));
        let why = |text: &str| widget_core::Reason::from(text);
        let gap = "Part of this period was not recorded; its orders and minutes are both left out.";
        let casualties = "Casualties were not recorded for this country.";
        let rows = vec![
            widget_core::TipRow::new("Casualties Dealt", TipValue::NotRecorded(why(casualties))),
            widget_core::TipRow::new("Actions", TipValue::Partial { figure: "171".into(), reason: why(gap), bound: widget_core::Bound::Partial }),
            widget_core::TipRow::new("Played", TipValue::Partial { figure: "0:08:26".into(), reason: why(gap), bound: widget_core::Bound::Partial }),
            widget_core::TipRow::new("Fleet", TipValue::NotRecorded(why("fleet.ships[3]"))),
            widget_core::TipRow::new("Progress", TipValue::NotApplicable(why("goal.progress"))),
        ];
        let tip = Tooltip::new("Imperial Japan", None, rows, scene_marks::Rect::new(100.0, 300.0, 700.0, 330.0));
        for frame in 0..3 {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("stateful card"), &tip, anchor, screen, Some(egui::pos2(300.0, 315.0))));
            out.textures_delta.clear();
        }
        let sheet = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("stateful card")).expect("the card is drawn");
        let texts: Vec<String> = sheet.laid.items.iter().filter_map(|placed| match &placed.kind {
            crate::menu::Kind::Text { text, .. } => Some(text.clone()),
            _ => None,
        }).collect();
        let drawn = |words: &str| texts.iter().filter(|text| text.as_str() == words).count();
        assert_eq!((drawn(casualties), drawn(gap)), (0, 0), "no reason sentence is drawn on the card: {texts:?}");
        assert_eq!((drawn(widget_core::body::STATE_NOT_RECORDED), drawn("Casualties Dealt, Fleet")), (1, 1), "every value not recorded is named on one line: {texts:?}");
        let shared = format!("{} \u{b7} Actions, Played", widget_core::tooltip::State::Partial.words());
        assert_eq!((drawn(&shared), drawn("171"), drawn("0:08:26")), (1, 1, 1), "figures known in part say it once, on one line naming them, beside other states: {texts:?}");
        assert!(!texts.iter().any(|text| text.contains("fleet.ships")), "and a reason not written for a reader stays in the log: {texts:?}");
        assert_eq!((drawn(widget_core::format::NOT_APPLICABLE_LABEL), drawn("N/A")), (1, 0), "a reading that does not apply says None, as its row does: {texts:?}");
        assert_eq!(sheet.elevation, Some(kit.c.tooltip_elevation), "a hover card lifts by the tooltip's own, tighter elevation");
        let reach = |role| tokens.elevation.get(role).iter().map(|layer| layer.y + layer.blur + layer.spread).fold(0.0, f32::max);
        assert!(reach(kit.c.tooltip_elevation) < reach(scene_style::ElevationRole::Overlay), "a tooltip's shadow reaches less far than a menu's");

        let only_partial = Tooltip { rows: tip.rows[1..3].to_vec(), ..tip };
        let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("shared state"), &only_partial, anchor, screen, Some(egui::pos2(300.0, 315.0))));
        out.textures_delta.clear();
        let sheet = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("shared state")).unwrap();
        let words: Vec<_> = sheet.laid.items.iter().filter_map(|placed| match &placed.kind {
            crate::menu::Kind::Text { text, .. } => Some(text.as_str()),
            _ => None,
        }).collect();
        assert!(words.contains(&"171") && words.contains(&"0:08:26"));
        let named = format!("{} \u{b7} Actions, Played", widget_core::tooltip::State::Partial.words());
        assert_eq!(words.iter().filter(|text| **text == named).count(), 1, "the state shared by every figure is stated once, naming the parts it covers: {words:?}");
    }

    #[test]
    fn a_hover_card_sits_beside_the_pointer_the_shell_tracks_even_when_the_chrome_never_saw_it_move() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, false);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let within = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(900.0, 700.0));
        let anchor = egui::Rect::from_min_max(egui::pos2(100.0, 400.0), egui::pos2(900.0, 438.0));
        let pointer = egui::pos2(320.0, 420.0);
        let tip = Tooltip::new("Demonstration of Military Achievements before the Reich's Assembled Allies", None, Vec::new(), scene_marks::Rect::new(100.0, 400.0, 900.0, 438.0));
        for frame in 0..3 {
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(frame)), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("hover card"), &tip, anchor, within, Some(pointer)));
            out.textures_delta.clear();
        }
        let sheet = crate::menu::sheets(&ctx).into_iter().next().expect("the hover card is drawn");
        assert_eq!(sheet.origin.0, anchor.left(), "on the row's label side, clear of the figures at its far edge");
        assert_eq!(sheet.origin.1, anchor.bottom() + styles.chrome.popover_gap, "a row as wide as the widget has no room beside it, so the card sits below it, clear of the row and the header");
        let short = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(900.0, 330.0));
        let first = egui::Rect::from_min_max(egui::pos2(100.0, 150.0), egui::pos2(900.0, 172.0));
        let rows: Vec<widget_core::TipRow> = (0..8).map(|n| widget_core::TipRow::new(format!("Field {n}"), TipValue::Figure(n.to_string()))).collect();
        let tall = Tooltip::new("Shinsaku Suzuki", None, rows, scene_marks::Rect::new(100.0, 150.0, 900.0, 172.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("short card"), &tall, first, short, Some(egui::pos2(300.0, 160.0))));
        out.textures_delta.clear();
        let card = crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("short card")).expect("the card is drawn");
        let texts: Vec<String> = card.laid.items.iter().filter_map(|placed| match &placed.kind {
            crate::menu::Kind::Text { text, .. } => Some(text.clone()),
            _ => None,
        }).collect();
        assert!(!texts.iter().any(|t| t.ends_with("More")), "a card in a short widget is bounded by the window, never cut to the widget with a count: {texts:?}");
        assert_eq!(texts.iter().filter(|t| t.starts_with("Field ")).count(), 8, "so it shows every line its cap keeps: {texts:?}");
        assert!(card.origin.1 + card.laid.size.1 <= screen.bottom() - styles.chrome.text_tooltip_edge + 0.5, "and stays inside the window without scrolling");
        let column = egui::Rect::from_min_max(egui::pos2(320.0, 160.0), egui::pos2(321.0, 540.0));
        let size = egui::vec2(240.0, 210.0);
        for x in [319.5, 320.0, 321.0, 322.0] {
            let at = egui::pos2(x, pointer.y);
            let placed = card_origin(&styles.chrome, Some(at), column, within, kit.bar, size, screen, false);
            assert_eq!(placed, egui::pos2(x + styles.chrome.tooltip_offset, column.top()), "the nearest recorded hour can be a pixel either side of the pointer");
        }
        let size_of = |tip: &Tooltip| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("hover card"), tip, anchor, within, Some(pointer)));
            out.textures_delta.clear();
            crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("hover card")).map(|sheet| sheet.laid.size)
        };
        let short = size_of(&Tooltip::new("Own Losses", None, Vec::new(), tip.anchor)).expect("a short card");
        assert_eq!(sheet.laid.size.0, styles.chrome.tooltip_max_width, "a long title fills the card's widest");
        assert!(sheet.laid.size.1 > short.1, "and wraps onto a second line inside it rather than running past its edge: {:?} against {:?}", sheet.laid.size, short);
        assert!(short.0 < styles.chrome.tooltip_min_width, "a label following a wide card sizes to its own text: {short:?}");

        let note = "Effective actions per minute: this player's orders per minute they played since this history began. Orders are the gameplay commands players give the game, such as moving units, starting production or picking a focus; clicks, selection and camera moves are not orders.";
        let card = Tooltip::new("eAPM", None, Vec::new(), tip.anchor).note(Some(note.to_owned()));
        let laid = {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("noted card"), &card, anchor, within, Some(pointer)));
            out.textures_delta.clear();
            crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("noted card")).expect("the noted card is drawn").laid
        };
        let measure = crate::menu::measure(&ctx);
        let text = crate::menu::layout::Text { tokens: &tokens, measure: &*measure };
        let (pad_x, pad_y) = (styles.chrome.tooltip_pad_x, styles.chrome.tooltip_pad_y);
        let placed = laid.items.iter().find(|item| matches!(&item.kind, crate::menu::Kind::Text { text, .. } if text == note)).expect("the note is laid out");
        let lines = text.wrap(note, TypeRole::Label, placed.rect.width(), usize::MAX).len() as f32;
        assert!(placed.rect.x1 <= laid.size.0 - pad_x + 0.5, "the note runs past the card's padding: {:?} in {:?}", placed.rect, laid.size);
        assert!(placed.rect.y0 + lines * tokens.type_scale.get(TypeRole::Label).line_height <= laid.size.1 - pad_y + 0.5, "the note's {lines} lines run past the card's foot: {:?} in {:?}", placed.rect, laid.size);
        assert_eq!(laid.size.0, styles.chrome.tooltip_max_width, "a long note widens the card to its widest before it wraps");
    }

    #[test]
    fn context_menu_confirm_escape_steps_back_before_closing_and_keys_wrap() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, true);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, true));
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            ..Default::default()
        };
        let items = [
            MenuItem::new("Rename").icon(Icon::Edit),
            MenuItem::new("Delete").icon(Icon::Trash).danger(true).confirm(Confirmation {
                title: "Delete Page?",
                action: "Delete Page",
            }),
        ];
        let anchor = AnchorRect::at(egui::pos2(100.0, 100.0));
        let id = egui::Id::new("test_ctx_menu");
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let res = context_menu(ui.ctx(), &kit, id, anchor, "Page Actions", &items);
            assert!(!res.closed);
        });
        out.textures_delta.clear();
        ctx.data_mut(|data| {
            data.insert_temp(
                id.with("context confirm"),
                ContextConfirmState { confirming: Some(1), entered_this_frame: false, back_to: None },
            );
        });
        let mut esc_input = raw;
        esc_input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut first_closed = true;
        let mut out = ctx.run_ui(esc_input.clone(), |ui| {
            let res = context_menu(ui.ctx(), &kit, id, anchor, "Page Actions", &items);
            first_closed = res.closed;
        });
        out.textures_delta.clear();
        assert!(!first_closed, "first Escape backs out of confirm step instead of closing menu");
        let mut second_closed = false;
        let mut out = ctx.run_ui(esc_input, |ui| {
            let res = context_menu(ui.ctx(), &kit, id, anchor, "Page Actions", &items);
            second_closed = res.closed;
        });
        out.textures_delta.clear();
        assert!(second_closed, "second Escape closes the menu");
    }

    #[test]
    fn style_owners_text_adapter_applies_size_weight_tracking_and_tabular_from_role() {
        for factor in [1.0_f32, 2.0_f32] {
            let scale = Scale::new(factor).unwrap();
            let mut tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
            tokens.type_scale.title.weight = 800;
            tokens.type_scale.title.tracking = 1.5 * factor;
            tokens.type_scale.ui.weight = 700;
            tokens.type_scale.ui.tracking = 0.75 * factor;
            tokens.type_scale.body.weight = 600;
            tokens.type_scale.body_strong.weight = 700;
            tokens.type_scale.label.weight = 600;
            let styles = FamilyStyles::at(scale);
            let kit = Kit::new(&tokens, &styles, false);

            let ctx = egui::Context::default();
            ctx.set_fonts(crate::style::fonts());
            ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0 * factor, 600.0 * factor))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                ui.label(kit.text("SettingsHeading", kit.c.heading_font, kit.c.overlay_ink));
                button(ui, &kit, Kind::Secondary, Size::Regular, "ActionButton");
                ui.label(kit.text("1936-01-11 11:00", kit.c.date_font, kit.c.button_ink));
                ui.label(kit.text("1936-08-08 08:00", kit.c.date_font, kit.c.button_ink));
            });
            output.textures_delta.clear();

            let texts = text_shapes(&output.shapes);
            for (needle, role) in [
                ("SettingsHeading", kit.c.heading_font),
                ("ActionButton", kit.c.button_font),
            ] {
                let spec = tokens.type_scale.get(role);
                let found = texts
                    .iter()
                    .find(|shape| shape.galley.text() == needle)
                    .unwrap_or_else(|| panic!("scale {factor}: missing text shape for {needle}"));
                let section = found.galley.job.sections.first().expect("text section");
                assert!(
                    (section.format.font_id.size - spec.size).abs() < 0.01,
                    "scale {factor} {needle}: size {} != {}",
                    section.format.font_id.size,
                    spec.size
                );
                assert_eq!(
                    wght_of(&section.format),
                    Some(f32::from(spec.weight)),
                    "scale {factor} {needle}: wght must follow {role:?} weight {}",
                    spec.weight
                );
                assert!(
                    (section.format.extra_letter_spacing - spec.tracking).abs() < 0.01,
                    "scale {factor} {needle}: tracking {} != {}",
                    section.format.extra_letter_spacing,
                    spec.tracking
                );
            }

            let narrow = texts
                .iter()
                .find(|shape| shape.galley.text() == "1936-01-11 11:00")
                .expect("narrow date");
            let wide = texts
                .iter()
                .find(|shape| shape.galley.text() == "1936-08-08 08:00")
                .expect("wide date");
            assert!(
                (narrow.galley.size().x - wide.galley.size().x).abs() < 0.05,
                "scale {factor}: tabular date figures must align: {} vs {}",
                narrow.galley.size().x,
                wide.galley.size().x
            );
        }
    }

    #[test]
    fn an_empty_state_plate_sits_at_the_centre_of_a_wide_area() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, true);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, true));
        ctx.enable_accesskit();
        for width in [700.0_f32, 1400.0, 2400.0] {
            let area = egui::Rect::from_min_size(egui::pos2(200.0, 0.0), egui::vec2(width, 900.0));
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(area.right(), 900.0))), ..Default::default() };
            let mut output = None;
            for _ in 0..3 {
                let mut ran = ctx.run_ui(raw.clone(), |ui| {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                        empty_state(ui, &kit, egui::Id::new("centred"), EmptyState { icon: Icon::Map, title: "Somewhere Else", action: Some((None, "Bring It Back")) });
                    });
                });
                ran.textures_delta.clear();
                output = Some(ran);
            }
            let update = output.expect("ran").platform_output.accesskit_update.take().expect("an accessibility tree");
            let bounds = update.nodes.iter().find(|(_, node)| node.label().as_deref() == Some("Bring It Back")).and_then(|(_, node)| node.bounds()).expect("the plate's button");
            let centre = f64::midpoint(bounds.x0, bounds.x1) as f32;
            assert!((centre - area.center().x).abs() < 2.0, "{width}: the plate centres in its area, whatever the width: {centre} against {}", area.center().x);
        }
    }

    #[test]
    fn style_owners_control_density_moves_paint_focus_and_pointer_bounds_together() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let mut styles = FamilyStyles::at(scale);
        let compact = 0.85_f32;
        styles.chrome.button_height *= compact;
        styles.chrome.button_small_height *= compact;
        styles.chrome.button_pad_x *= compact;
        styles.chrome.button_small_pad_x *= compact;
        styles.chrome.field_height *= compact;
        styles.chrome.field_pad_x *= compact;

        let kit = Kit::new(&tokens, &styles, false);
        let ring = &tokens.focus_ring;
        let focus_stroke = Stroke::new(ring.width, kit.ink(ring.colour));

        for kind in ["button", "button_small", "field"] {
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::style::fonts());
            ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
            let mut text = String::new();
            let mut target_id = None;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))),
                ..Default::default()
            };
            let mut first = ctx.run_ui(raw.clone(), |ui| {
                let response = match kind {
                    "button" => button(ui, &kit, Kind::Secondary, Size::Regular, "Save"),
                    "button_small" => button(ui, &kit, Kind::Secondary, Size::Small, "Copy"),
                    "field" => field(ui, &kit, &mut text, "Search", egui::Id::new("density_field")),
                    _ => unreachable!(),
                };
                target_id = Some(response.id);
            });
            first.textures_delta.clear();
            let id = target_id.unwrap();
            ctx.memory_mut(|memory| memory.request_focus(id));
            let mut measured = None;
            let mut output = ctx.run_ui(raw, |ui| {
                let response = match kind {
                    "button" => button(ui, &kit, Kind::Secondary, Size::Regular, "Save"),
                    "button_small" => button(ui, &kit, Kind::Secondary, Size::Small, "Copy"),
                    "field" => field(ui, &kit, &mut text, "Search", egui::Id::new("density_field")),
                    _ => unreachable!(),
                };
                measured = Some((response.rect, response.interact_rect, response.has_focus()));
            });
            output.textures_delta.clear();
            let (rect, interact_rect, focused) = measured.unwrap();
            assert!(focused, "{kind}: control should hold focus on second pass");
            let expected_h = match kind {
                "button" => kit.c.button_height,
                "button_small" => kit.c.button_small_height,
                "field" => kit.c.field_height,
                _ => unreachable!(),
            };
            assert!(
                (rect.height() - expected_h).abs() <= 0.5,
                "{kind}: height {} must follow compact density token {expected_h}",
                rect.height()
            );
            assert_eq!(rect, interact_rect, "{kind}: paint and pointer bounds must match");

            let rects = rect_shapes(&output.shapes);
            let has_focus_ring = [rect, rect.expand(ring.offset + ring.width)].into_iter().any(|around| {
                rects.iter().any(|shape| shape.stroke == focus_stroke && (shape.rect.min - around.min).length() <= 1.0 && (shape.rect.max - around.max).length() <= 1.0)
            });
            assert!(
                has_focus_ring,
                "{kind}: focused control must paint the token's focus ring {focus_stroke:?} along its bounds {rect:?} or outside them by the ring's offset"
            );
        }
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
