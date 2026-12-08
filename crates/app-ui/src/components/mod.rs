pub mod calendar;
pub mod picker;

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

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
}

pub use chrome_controls::{Kind, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Back,
    On,
    Play,
    Pause,
    Up,
    Down,
    Left,
    Right,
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
}

#[derive(Clone, Debug)]
pub struct PopoverConfig<'a> {
    pub id: egui::Id,
    pub anchor: AnchorRect,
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
    keyboard: bool,
    autofocused: bool,
    pub escape_consumed: bool,
    pub close_requested: bool,
    pub keep_open: bool,
}

impl PopoverScope {
    pub fn opened(just_opened: bool, keyboard: bool) -> Self {
        Self { just_opened, keyboard, autofocused: false, escape_consumed: false, close_requested: false, keep_open: false }
    }

    pub fn autofocus(&mut self, response: &Response) {
        let typed = egui::text_edit::TextEditState::load(&response.ctx, response.id).is_some();
        if self.just_opened && !self.autofocused && (self.keyboard || typed) {
            response.request_focus();
            self.autofocused = true;
        }
    }

    pub fn consume_escape(&mut self) {
        self.escape_consumed = true;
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
    pub reset: Option<&'a str>,
    pub delete: Option<&'a str>,
    pub close: &'a str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopoverHeadingOutcome {
    pub reset: bool,
    pub delete: bool,
    pub close: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirmation<'a> {
    pub title: &'a str,
    pub detail: &'a str,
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

pub fn shadow_of(layer: &scene_style::ShadowLayer) -> egui::Shadow {
    let whole = |v: f32| v.round().clamp(0.0, f32::from(u8::MAX)) as u8;
    egui::Shadow {
        offset: [layer.x.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8, layer.y.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8],
        blur: whole(layer.blur),
        spread: whole(layer.spread),
        color: Color32::from_rgba_unmultiplied(layer.colour.srgb.r, layer.colour.srgb.g, layer.colour.srgb.b, scene_style::pack_alpha(layer.colour.alpha)),
    }
}

pub fn panel_plate(kit: &Kit) -> egui::Frame {
    let c = &kit.c;
    let surface = scene_style::GlassSurface::Panel;
    let tier = if kit.tokens.material(surface).solid { scene_style::GlassTier::Solid } else { scene_style::GlassTier::Flat };
    let glass = kit.tokens.glass(tier, surface);
    let fill = Color32::from_rgba_unmultiplied(glass.tint.srgb.r, glass.tint.srgb.g, glass.tint.srgb.b, scene_style::pack_alpha(glass.tint.alpha));
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(c.control_stroke, kit.ink(c.divider_line)))
        .corner_radius(kit.radius(c.overlay_radius))
        .shadow(shadow_of(&glass.shadow[0]))
}

pub fn overlay_plate(kit: &Kit, level: SurfaceLevel) -> egui::Frame {
    let c = &kit.c;
    let glass = kit.tokens.glass(scene_style::GlassTier::Flat, scene_style::GlassSurface::Overlay);
    let shadow = match level {
        SurfaceLevel::Overlay | SurfaceLevel::Window => shadow_of(glass.shadow.last().unwrap_or(&glass.shadow[0])),
        SurfaceLevel::Tooltip => shadow_of(&glass.shadow[0]),
    };
    let (radius, pad_x, pad_y) = match level {
        SurfaceLevel::Overlay => (kit.radius(c.overlay_radius), c.popover_pad, c.popover_pad),
        SurfaceLevel::Window => (kit.radius(c.overlay_radius), 0.0, 0.0),
        SurfaceLevel::Tooltip => (kit.radius(c.chip_radius), c.text_tooltip_pad_x, c.text_tooltip_pad_y),
    };
    egui::Frame::new()
        .fill(kit.ink(c.overlay_plate))
        .stroke(Stroke::new(c.control_stroke, kit.ink(c.overlay_edge)))
        .corner_radius(radius)
        .shadow(shadow)
        .inner_margin(Kit::margin(pad_x, pad_y))
}

impl Kit {
    pub fn new(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Self {
        Self { c: styles.chrome, tokens: tokens.clone(), bar: styles.frame.header_height, reduced, frame: styles.frame }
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

    pub fn insets(left: f32, right: f32, top: f32, bottom: f32) -> Margin {
        let at = |v: f32| v.round().clamp(0.0, f32::from(i8::MAX)) as i8;
        Margin { left: at(left), right: at(right), top: at(top), bottom: at(bottom) }
    }

    pub fn corner(radius: f32) -> CornerRadius {
        CornerRadius::same(radius.round().clamp(0.0, f32::from(u8::MAX)) as u8)
    }

    pub fn overlay(&self) -> egui::Frame {
        overlay_plate(self, SurfaceLevel::Overlay)
    }

    pub fn floating(&self) -> Kit {
        Kit { c: self.c.floating(), ..self.clone() }
    }

    pub fn ground(&self) -> egui::Frame {
        egui::Frame::new().fill(self.ink(self.c.overlay_ground)).corner_radius(self.radius(self.c.overlay_radius))
    }

    pub fn compact(&self) -> Kit {
        let mut kit = self.clone();
        let c = &mut kit.c;
        c.menu_row_min_height = c.widget_menu_row_height;
        c.menu_row_pad_x = c.widget_menu_row_pad_x;
        c.menu_row_pad_y = c.widget_menu_row_pad_y;
        c.menu_row_gap = c.widget_menu_row_gap;
        c.menu_icon_size = c.widget_menu_icon_size;
        c.menu_pad = c.widget_menu_pad;
        c.popover_pad = c.widget_menu_pad;
        c.popover_compact_pad = c.widget_menu_pad;
        c.picker_pad = c.widget_menu_pad;
        c.picker_row_height = c.widget_menu_row_height;
        c.picker_search_height = c.widget_control_height;
        c.picker_mode_tab_height = c.widget_tab_height;
        c.field_height = c.widget_control_height;
        c.field_pad_x = c.widget_control_pad_x;
        c.button_small_height = c.widget_control_height;
        c.button_small_pad_x = c.widget_control_pad_x;
        c.row_height = c.widget_settings_row_height;
        c.tab_height = c.widget_tab_height;
        c.tab_pad_x = c.widget_tab_pad_x;
        c.tab_track_pad = c.widget_tab_track_pad;
        c.popover_heading_height = c.widget_heading_height;
        c.popover_action_size = c.widget_action_size;
        c.popover_reset_height = c.widget_control_height;
        kit
    }

    pub fn menu_width<'a>(&self, ctx: &egui::Context, labels: impl IntoIterator<Item = &'a str>, icons: bool) -> f32 {
        let c = &self.c;
        let font = self.font(TypeRole::Body);
        let widest = labels.into_iter().map(|label| ctx.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), font.clone(), Color32::PLACEHOLDER).size().x)).fold(0.0, f32::max);
        let slot = c.menu_icon_size + c.menu_row_gap;
        let row = c.menu_row_pad_x + if icons { slot } else { 0.0 } + widest + slot + c.menu_row_pad_x;
        (row + c.menu_pad + c.menu_pad).ceil().max(c.widget_menu_min_width)
    }

    pub fn track(&self) -> egui::Frame {
        egui::Frame::new().fill(self.ink(self.c.tab_track_band)).corner_radius(self.radius(self.c.chip_radius)).inner_margin(Self::margin(self.c.tab_track_pad, self.c.tab_track_pad))
    }
}

pub fn overlay<R>(ui: &mut Ui, kit: &Kit, frame: egui::Frame, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ground = kit.ground().corner_radius(frame.corner_radius);
    ground.show(ui, |ui| frame.show(ui, add).inner).inner
}

pub fn floating<R>(ui: &mut Ui, kit: &Kit, frame: egui::Frame, add: impl FnOnce(&mut Ui, &Kit) -> R) -> R {
    let on = kit.floating();
    *ui.visuals_mut() = crate::style::visuals(&on.tokens, &on.c);
    let shown = on.ground().corner_radius(frame.corner_radius).show(ui, |ui| frame.show(ui, |ui| add(ui, &on)).inner);
    rim(ui.painter(), &on, shown.response.rect, frame.corner_radius);
    shown.inner
}

pub fn menu_button<R>(ui: &mut Ui, kit: &Kit, title: RichText, add: impl FnOnce(&mut Ui, &Kit) -> R) -> egui::InnerResponse<Option<R>> {
    let on = kit.floating();
    ui.menu_button(title, |ui| {
        *ui.visuals_mut() = crate::style::visuals(&on.tokens, &on.c);
        let inner = add(ui, &on);
        if let Some(rect) = ui.ctx().memory(|memory| memory.area_rect(ui.layer_id().id)) {
            rim(&ui.ctx().layer_painter(ui.layer_id()), &on, rect, ui.visuals().menu_corner_radius);
        }
        inner
    })
}

fn rim(painter: &egui::Painter, kit: &Kit, rect: egui::Rect, radius: CornerRadius) {
    let c = &kit.c;
    let ink = kit.ink(c.overlay_highlight);
    if ink.a() == 0 {
        return;
    }
    let half = f32::midpoint(c.control_stroke, 0.0);
    let edge = rect.shrink(half);
    let round = (f32::from(radius.nw) - half).clamp(0.0, f32::midpoint(edge.width().min(edge.height()), 0.0));
    if round <= 0.0 {
        painter.hline(edge.x_range(), edge.top(), Stroke::new(c.control_stroke, ink));
        return;
    }
    let steps = round.ceil() as usize;
    let at = |centre: f32, side: f32, step: usize| {
        let turn = FRAC_PI_2 * step as f32 / steps as f32;
        egui::pos2(centre + side * round * turn.cos(), edge.top() + round - round * turn.sin())
    };
    let left = (0..=steps).map(|step| at(edge.left() + round, -1.0, step));
    let right = (0..=steps).rev().map(|step| at(edge.right() - round, 1.0, step));
    let floor = edge.top() + round;
    let fade = egui::epaint::ColorMode::UV(Arc::new(move |_, point: egui::Pos2| ink.gamma_multiply(((floor - point.y) / round).clamp(0.0, 1.0))));
    painter.add(egui::epaint::PathShape::line(left.chain(right).collect(), egui::epaint::PathStroke { width: c.control_stroke, color: fade, kind: StrokeKind::Middle }));
}

const KEYBOARD_LED: &str = "input keyboard led";

pub fn note_input(ctx: &egui::Context, events: &[egui::Event]) {
    let led = events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton { pressed: true, .. } => Some(false),
        egui::Event::Key { pressed: true, .. } | egui::Event::AccessKitActionRequest(_) => Some(true),
        _ => None,
    });
    if let Some(led) = led {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(KEYBOARD_LED), led));
    }
}

pub fn keyboard_led(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::new(KEYBOARD_LED))).unwrap_or(true)
}

fn focus_ring(ui: &Ui, kit: &Kit, rect: egui::Rect, radius: CornerRadius) {
    chrome_controls::focus_ring(ui, &kit.c, &kit.tokens, rect, radius);
}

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

fn text_tooltip_in(ctx: &egui::Context, kit: &Kit, id: egui::Id, text: &str, anchor: egui::Rect, surface: Option<egui::Rect>, compact: bool) {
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
    let shape = crate::menu::Surface { id, label: "", order: egui::Order::Tooltip, padding: Vec2::new(c.text_tooltip_pad_x, pad_y), width: None, min_width: 0.0, max_height: None, interactable: false, scrim: false, radius: Some(c.overlay_radius), elevation: None };
    let scope = PopoverScope::opened(held.is_none(), false);
    let place = |size: Vec2| tooltip_origin(c, anchor, surface, size, viewport);
    let _ = crate::menu::surface(ctx, &on, &shape, scope, opacity, place, |m| {
        let inner = (max_width - c.text_tooltip_pad_x - c.text_tooltip_pad_x).max(0.0);
        m.boxed(taffy::Style { max_size: taffy::Size { width: taffy::prelude::length(inner), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| m.wrapped(text, TypeRole::Label, on.c.overlay_ink));
    });
}

pub fn on_hover_tooltip(response: Response, kit: &Kit, text: &str, compact: bool) -> Response {
    let armed = response.id.with("hover tip armed");
    if !response.hovered() {
        response.ctx.data_mut(|data| data.remove::<bool>(armed));
        return response;
    }
    let moved = response.ctx.input(|input| input.pointer.delta() != Vec2::ZERO || input.events.iter().any(|event| matches!(event, egui::Event::PointerMoved(_))));
    let ready = response.ctx.data_mut(|data| {
        let held = data.get_temp_mut_or(armed, moved);
        *held |= moved;
        *held
    });
    if ready && !text.is_empty() {
        let surface = popover_surface(&response.ctx, response.layer_id);
        text_tooltip_in(&response.ctx, kit, response.id.with("hover tip"), text, response.rect, surface, compact);
    }
    response
}

pub use chrome_controls::status::{Disclosure, Layout as StatusLayout, Press, Status, Tone as StatusTone};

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
    let hooks = chrome_controls::status::Hooks { tip: &tip, disclosure, reduced: kit.reduced, alert: Some(&alert) };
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
    let c = &kit.c;
    let (height, pad, glyph) = match size {
        Size::Regular => (c.button_height, c.button_pad_x, c.nav_action_glyph_size),
        Size::Small => (c.button_small_height, c.button_small_pad_x, c.popover_small_icon_size),
    };
    let ink = match kind {
        Kind::Primary => kit.ink(c.primary_ink),
        Kind::Secondary => kit.ink(c.button_ink),
        Kind::Quiet => kit.ink(c.quiet_ink),
        Kind::Danger => kit.ink(c.danger_ink),
    };
    let galley = egui::WidgetText::from(kit.weighted(label, c.button_font, ink)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default);
    let width = (pad + pad + glyph + c.edit_button_gap + galley.size().x).ceil().max(height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let radius = kit.radius(c.chip_radius);
    let band = match kind {
        Kind::Primary => kit.ink(c.primary_band),
        Kind::Danger => kit.faded(c.danger_band, c.danger_opacity),
        _ if response.is_pointer_button_down_on() => kit.ink(c.button_press_band),
        _ if response.hovered() || response.has_focus() => kit.ink(c.button_hover_band),
        Kind::Quiet => Color32::TRANSPARENT,
        Kind::Secondary => kit.ink(c.button_band),
    };
    let line = if kind == Kind::Secondary { Stroke::new(c.control_stroke, kit.ink(c.control_line)) } else { Stroke::NONE };
    let painter = ui.painter();
    painter.rect(rect, radius, band, line, StrokeKind::Inside);
    let content = Vec2::new(glyph + c.edit_button_gap + galley.size().x, glyph.max(galley.size().y));
    let inner = egui::Align2::CENTER_CENTER.align_size_within_rect(content, rect);
    icons::paint(painter, egui::Align2::LEFT_CENTER.align_size_within_rect(Vec2::splat(glyph), inner), icon, ink);
    painter.galley(egui::Align2::RIGHT_CENTER.align_size_within_rect(galley.size(), inner).min, galley, ink);
    if response.has_focus() {
        focus_ring(ui, kit, rect, radius);
    }
    response
}

pub fn field(ui: &mut Ui, kit: &Kit, text: &mut String, name: &str, id: egui::Id) -> Response {
    let c = &kit.c;
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size.y = c.field_height;
            ui.add(
                egui::TextEdit::singleline(text)
                    .id(id)
                    .hint_text(kit.text(name, c.field_font, c.quiet_ink))
                    .font(kit.font(c.field_font))
                    .margin(Kit::margin(c.field_pad_x, 0.0))
                    .vertical_align(egui::Align::Center)
                    .min_size(Vec2::new(0.0, c.field_height))
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
    response
}

pub fn row(ui: &mut Ui, kit: &Kit, selected: bool, label: &str) -> Response {
    let c = &kit.c;
    let radius = kit.radius(c.control_radius);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(c.row_pad_x, 0.0);
            ui.spacing_mut().interact_size.y = c.row_height;
            let width = ui.available_width();
            ui.add(egui::Button::selectable(selected, kit.text(label, c.button_font, c.row_ink)).min_size(Vec2::new(width, c.row_height)).corner_radius(radius))
        })
        .inner;
    if response.has_focus() {
        focus_ring(ui, kit, response.rect, radius);
    }
    response
}

pub fn tab(ui: &mut Ui, kit: &Kit, selected: bool, label: &str) -> Response {
    let c = &kit.c;
    let ink = if selected { c.tab_selected_ink } else { c.tab_ink };
    let radius = kit.radius(c.chip_radius);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(c.tab_pad_x, 0.0);
            ui.spacing_mut().interact_size = Vec2::new(c.tab_height, c.tab_height);
            let fill = if selected { kit.ink(c.tab_selected_band) } else { Color32::TRANSPARENT };
            ui.add(egui::Button::new(kit.text(label, c.tab_font, ink)).selected(selected).fill(fill).frame_when_inactive(selected).corner_radius(radius).min_size(Vec2::new(c.tab_height, c.tab_height)))
        })
        .inner;
    if response.has_focus() {
        focus_ring(ui, kit, response.rect, radius);
    }
    response
}

pub fn heading(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.heading_font, kit.c.overlay_ink))
}

pub fn notice(ui: &mut Ui, kit: &Kit, tone: Severity, text: &str, action: Option<&str>) -> bool {
    let c = &kit.c;
    let (band, ink) = match tone {
        Severity::Warning => (kit.faded(c.notice_band, c.notice_opacity), c.notice_ink),
        Severity::Error => (kit.faded(c.error_band, c.notice_opacity), c.error_ink),
    };
    let mut pressed = false;
    let frame = egui::Frame::new().fill(band).corner_radius(kit.radius(c.control_radius)).inner_margin(Kit::margin(c.notice_pad_x, c.notice_pad_y));
    overlay(ui, kit, frame, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = c.notice_gap;
            icons::draw(ui, c.menu_icon_size, Icon::Alert, kit.ink(ink));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(kit.text(text, TypeRole::Body, ink)).wrap());
                if let Some(action) = action {
                    ui.add_space(c.popover_compact_pad);
                    pressed = button(ui, kit, Kind::Secondary, Size::Small, action).clicked();
                }
            });
        });
    });
    pressed
}

#[derive(Clone, Copy, Debug)]
pub struct EmptyState<'a> {
    pub icon: Icon,
    pub title: &'a str,
    pub detail: &'a str,
    pub action: Option<(Option<Icon>, &'a str)>,
    pub error: bool,
    pub dashed: bool,
}

fn dashed_rect_border(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke, dash: f32, gap: f32) {
    let step = (dash + gap).max(1.0);
    let draw_span = |a: egui::Pos2, b: egui::Pos2| {
        let total = a.distance(b);
        if total <= 0.0 {
            return;
        }
        let dir = (b - a) / total;
        let mut at = 0.0;
        while at < total {
            let end = (at + dash).min(total);
            painter.line_segment([a + dir * at, a + dir * end], stroke);
            at += step;
        }
    };
    draw_span(rect.left_top(), rect.right_top());
    draw_span(rect.right_top(), rect.right_bottom());
    draw_span(rect.right_bottom(), rect.left_bottom());
    draw_span(rect.left_bottom(), rect.left_top());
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
            let mut plate = panel_plate(kit).inner_margin(Kit::margin(c.modal_pad_x, c.modal_pad_y));
            if state.dashed {
                plate = plate.stroke(Stroke::NONE);
            }
            let inner_w = (card_w - c.modal_pad_x - c.modal_pad_x).max(c.popover_min_size);
            let card = plate.show(ui, |ui| {
                ui.set_width(inner_w);
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (tile_rect, _) = ui.allocate_exact_size(Vec2::splat(c.empty_icon_tile_size), Sense::hover());
                    let tile_fill = if state.error { kit.faded(c.error_band, c.notice_opacity) } else { kit.ink(c.button_hover_band) };
                    let icon_ink = if state.error { kit.ink(c.negative_ink) } else { kit.ink(c.quiet_ink) };
                    ui.painter().rect(tile_rect, kit.radius(c.control_radius), tile_fill, Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
                    icons::paint(ui.painter(), egui::Rect::from_center_size(tile_rect.center(), Vec2::splat(c.empty_icon_size)), state.icon, icon_ink);
                    ui.add_space(c.settings_row_pad_y);
                    ui.add(egui::Label::new(kit.text(state.title, c.empty_title_font, c.overlay_ink)).wrap());
                    if !state.detail.is_empty() {
                        ui.add_space(c.popover_gap);
                        ui.scope(|ui| {
                            ui.set_max_width(c.empty_detail_max_width.min(inner_w));
                            ui.add(egui::Label::new(kit.text(state.detail, TypeRole::Body, c.quiet_ink)).wrap());
                        });
                    }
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
            if state.dashed {
                dashed_rect_border(ui.painter(), card.response.rect, Stroke::new(c.control_stroke, kit.ink(c.divider_line)), c.dash_length, c.dash_gap);
            }
        });
        ui.add_space(c.empty_page_pad_y);
    });
    if prev_h.is_none_or(|was| (was - measured).abs() > 1.0) && measured > 0.0 {
        ctx.data_mut(|data| data.insert_temp(height_key, measured));
        ctx.request_repaint();
    }
    pressed
}

pub fn loading_state(ctx: &egui::Context, kit: &Kit, id: egui::Id, area: egui::Rect, title: &str, loading: Option<&str>) -> Option<Response> {
    loading_state_with(ctx, kit, id, area, title, loading.is_some(), None, loading)
}

#[allow(clippy::too_many_arguments, reason = "centred loading plate takes context, kit, identity, bounds, heading, visibility, optional quantity line, and optional hover detail")]
pub fn loading_state_with(
    ctx: &egui::Context,
    kit: &Kit,
    id: egui::Id,
    area: egui::Rect,
    title: &str,
    active: bool,
    detail: Option<&str>,
    hover: Option<&str>,
) -> Option<Response> {
    let c = &kit.c;
    let parts_key = id.with("loading parts");
    let detail_key = id.with("loading detail");
    if active {
        match hover {
            Some(parts) => {
                ctx.data_mut(|data| {
                    data.insert_temp(parts_key, parts.to_owned());
                });
            }
            None => ctx.data_mut(|data| data.remove::<String>(parts_key)),
        }
        match detail {
            Some(text) => {
                ctx.data_mut(|data| {
                    data.insert_temp(detail_key, text.to_owned());
                });
            }
            None => ctx.data_mut(|data| data.remove::<String>(detail_key)),
        }
    }
    let enter = scene_style::Motion { duration_ms: c.empty_rise_ms, easing: kit.tokens.motion.overlay_in.easing };
    let leave = kit.tokens.motion.overlay_out;
    let time = match (kit.reduced, active) {
        (true, _) => 0.0,
        (false, true) => enter.seconds(),
        (false, false) => leave.seconds(),
    };
    let shown = ctx.animate_bool_with_time(id.with("loading shown"), active, time);
    if shown <= 0.0 {
        ctx.data_mut(|data| {
            data.remove::<String>(parts_key);
            data.remove::<String>(detail_key);
        });
        return None;
    }
    let parts = ctx.data(|data| data.get_temp::<String>(parts_key)).unwrap_or_default();
    let detail_text = ctx.data(|data| data.get_temp::<String>(detail_key)).unwrap_or_default();
    let (opacity, offset_y) = if active && time > 0.0 {
        let eased = enter.progress(shown * time);
        (eased, c.empty_rise_offset * (1.0 - eased))
    } else {
        (shown, 0.0)
    };
    if !kit.reduced {
        ctx.request_repaint();
    }
    let card_w = (area.width() - c.page_pad_x).max(c.min_content_width).min(c.modal_width);
    let inner_w = (card_w - c.modal_pad_x - c.modal_pad_x).max(c.popover_min_size);
    let shown_area = egui::Area::new(id)
        .order(egui::Order::Middle)
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(area.center() + Vec2::new(0.0, offset_y))
        .constrain(false)
        .interactable(true)
        .show(ctx, |ui| {
            ui.multiply_opacity(opacity);
            let card = panel_plate(kit).inner_margin(Kit::margin(c.modal_pad_x, c.modal_pad_y)).show(ui, |ui| {
                ui.set_width(inner_w);
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (tile, _) = ui.allocate_exact_size(Vec2::splat(c.empty_icon_tile_size), Sense::hover());
                    ui.painter().rect(tile, kit.radius(c.control_radius), kit.ink(c.button_hover_band), Stroke::new(c.control_stroke, kit.ink(c.divider_line)), StrokeKind::Inside);
                    turning_arc(ui, kit, egui::Rect::from_center_size(tile.center(), Vec2::splat(c.empty_icon_size)));
                    ui.add_space(c.settings_row_pad_y);
                    ui.add(egui::Label::new(kit.text(title, c.empty_title_font, c.overlay_ink)).wrap().selectable(false));
                    if !detail_text.is_empty() {
                        ui.add_space(c.popover_gap);
                        ui.add(egui::Label::new(kit.text(&detail_text, TypeRole::Label, c.quiet_ink)).wrap().selectable(false));
                    }
                });
            });
            let response = ui.interact(card.response.rect, id.with("plate"), Sense::HOVER | Sense::FOCUSABLE);
            response.widget_info(|| WidgetInfo::labeled(WidgetType::ProgressIndicator, true, title));
            response
        });
    let plate = shown_area.response.rect;
    let fit = (area.width() / plate.width()).min(area.height() / plate.height()).min(1.0);
    let transform = if fit < 1.0 && fit > 0.0 {
        let centre = area.center().to_vec2();
        egui::emath::TSTransform::from_translation(centre) * egui::emath::TSTransform::from_scaling(fit) * egui::emath::TSTransform::from_translation(-centre)
    } else {
        egui::emath::TSTransform::IDENTITY
    };
    ctx.set_transform_layer(shown_area.response.layer_id, transform);
    let response = shown_area.inner;
    if !parts.is_empty() {
        if response.hovered() {
            return Some(on_hover_tooltip(response, kit, &parts, false));
        }
        if response.has_focus() {
            text_tooltip_in(ctx, kit, response.id.with("hover tip"), &parts, response.rect, None, false);
        }
    }
    Some(response)
}

fn turning_arc(ui: &Ui, kit: &Kit, rect: egui::Rect) {
    let c = &kit.c;
    let stroke = c.bar_ring_stroke;
    let centre = rect.center();
    let ring = f32::midpoint(rect.width().min(rect.height()), 0.0) - f32::midpoint(stroke, 0.0);
    ui.painter().circle_stroke(centre, ring, Stroke::new(stroke, kit.ink(c.shell_track)));
    let turn = if kit.reduced { 0.0 } else { (ui.input(|input| input.time) as f32 / widget_core::pose::seconds(kit.frame.spinner_turn_ms)).fract() * std::f32::consts::TAU };
    let steps = ring.ceil().max(1.0) as usize;
    let points: Vec<egui::Pos2> = (0..=steps).map(|at| centre + Vec2::angled(turn - FRAC_PI_2 + FRAC_PI_2 * at as f32 / steps as f32) * ring).collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(stroke, kit.ink(c.shell_accent_tint))));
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
            let fill = if state.error { kit.faded(c.error_band, c.notice_opacity) } else { kit.ink(c.button_hover_band) };
            let ink = if state.error { kit.ink(c.negative_ink) } else { kit.ink(c.quiet_ink) };
            ui.painter().circle_filled(disc.center(), f32::midpoint(disc.width(), 0.0), fill);
            icons::paint(ui.painter(), egui::Rect::from_center_size(disc.center(), Vec2::splat(c.empty_icon_size)), state.icon, ink);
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

fn triangle(painter: &egui::Painter, box_: egui::Rect, mark: Mark, ink: Color32) {
    let points = match mark {
        Mark::Back | Mark::Left => vec![box_.left_center(), box_.right_top(), box_.right_bottom()],
        Mark::Up => vec![box_.center_top(), box_.right_bottom(), box_.left_bottom()],
        Mark::Down => vec![box_.left_top(), box_.right_top(), box_.center_bottom()],
        Mark::On | Mark::Play | Mark::Right | Mark::Pause => vec![box_.left_top(), box_.right_center(), box_.left_bottom()],
    };
    painter.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
}

pub fn mark(ui: &mut Ui, kit: &Kit, mark: Mark, name: &str, enabled: bool) -> Response {
    let c = &kit.c;
    let side = c.icon_button_size;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    let fill = if !enabled {
        Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else if response.hovered() || response.has_focus() {
        kit.ink(c.button_hover_band)
    } else {
        kit.ink(c.button_band)
    };
    let painter = ui.painter();
    let shape = if mark == Mark::Play || mark == Mark::Pause { c.round_radius } else { c.chip_radius };
    painter.rect_filled(rect, kit.radius(shape), fill);
    if response.has_focus() {
        focus_ring(ui, kit, rect, kit.radius(shape));
    }
    let ink = if enabled { kit.ink(c.transport_mark) } else { kit.faded(c.transport_mark, c.disabled_opacity) };
    let box_ = egui::Rect::from_center_size(rect.center(), Vec2::splat(c.transport_mark_size));
    match mark {
        Mark::Pause => {
            let bar = c.transport_bar_width;
            painter.rect_filled(egui::Rect::from_min_max(box_.left_top(), egui::pos2(box_.left() + bar, box_.bottom())), CornerRadius::ZERO, ink);
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(box_.right() - bar, box_.top()), box_.right_bottom()), CornerRadius::ZERO, ink);
        }
        _ => triangle(painter, box_, mark, ink),
    }
    on_hover_tooltip(response, kit, name, false)
}

fn tone_ink(c: &ChromeStyle, tone: Tone) -> ColourRole {
    match tone {
        Tone::Default => c.overlay_ink,
        Tone::Positive => c.positive_ink,
        Tone::Negative => c.negative_ink,
        Tone::Muted => c.overlay_quiet_ink,
    }
}

fn tip_value(c: &ChromeStyle, value: &TipValue, tone: Tone) -> (String, TypeRole, ColourRole) {
    match crate::details::layout::value_text(value) {
        (text, true) => (text, c.tooltip_font, c.overlay_quiet_ink),
        (text, false) => (text, if tone == Tone::Muted { c.tooltip_font } else { c.tooltip_value_font }, tone_ink(c, tone)),
    }
}

pub fn tooltip_origin_above(c: &ChromeStyle, pointer: Option<egui::Pos2>, anchor: egui::Rect, within: egui::Rect, size: Vec2, viewport: egui::Rect) -> egui::Pos2 {
    use scene_style::ChromeTooltipAlign;
    let x = match c.tooltip_align {
        ChromeTooltipAlign::Cursor => pointer.filter(|p| anchor.contains(*p)).map_or(anchor.right(), |p| p.x) + c.tooltip_offset,
        ChromeTooltipAlign::Above | ChromeTooltipAlign::Below => anchor.center().x - f32::midpoint(size.x, 0.0),
    };
    let floor = within.top().max(viewport.top() + c.text_tooltip_edge);
    egui::pos2(tip_left(c, x, size.x, viewport), tip_top(c, anchor, size.y, viewport, floor, c.tooltip_align == ChromeTooltipAlign::Below))
}

pub fn tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, tip: &Tooltip, anchor: egui::Rect, within: egui::Rect, pointer: Option<egui::Pos2>) {
    let on = kit.floating();
    let c = &on.c;
    let viewport = ctx.content_rect();
    let shape = crate::menu::Surface {
        id,
        label: "",
        order: egui::Order::Tooltip,
        padding: Vec2::new(c.tooltip_pad_x, c.tooltip_pad_y),
        width: None,
        min_width: c.tooltip_min_width,
        max_height: None,
        interactable: false,
        scrim: false,
        radius: Some(c.tooltip_radius),
        elevation: None,
    };
    let place = |size: Vec2| tooltip_origin_above(c, pointer, anchor, within, size, viewport);
    let inner = (c.tooltip_max_width - c.tooltip_pad_x - c.tooltip_pad_x).max(0.0);
    let measure = crate::menu::measure(ctx);
    let natural = |text: &str, role: TypeRole| measure.width(text, &on.tokens.type_scale.get(role)).ceil();
    let named = tip.sub.as_deref().map_or(0.0, |sub| natural(sub, TypeRole::Label)).max(natural(&tip.title, c.tooltip_title_font));
    let beside = if tip.art.is_some() { c.tooltip_flag_width + c.tooltip_head_gap } else { 0.0 };
    let head = named.min((inner - beside).max(0.0));
    let lines = tip.lines();
    let _ = crate::menu::surface(ctx, &on, &shape, PopoverScope::opened(false, false), 1.0, place, |m| {
        m.boxed(taffy::Style { max_size: taffy::Size { width: taffy::prelude::length(inner), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| {
            m.row(c.tooltip_head_gap, |m| {
                if let Some(art) = &tip.art {
                    m.art(art.clone(), c.tooltip_flag_width, c.tooltip_flag_height, c.flag_radius);
                }
                m.boxed(taffy::Style { size: taffy::Size { width: taffy::prelude::length(head), height: taffy::prelude::auto() }, ..crate::menu::build::column(0.0) }, |m| {
                    m.wrapped(&tip.title, c.tooltip_title_font, c.overlay_ink);
                    if let Some(sub) = &tip.sub {
                        m.wrapped(sub, TypeRole::Label, c.overlay_quiet_ink);
                    }
                    if let Some(hour) = tip.hour {
                        m.text(&widget_core::date::format_date_time(hour), TypeRole::Label, c.overlay_quiet_ink);
                    }
                    if tip.pinned {
                        m.text(widget_core::tooltip::PINNED, TypeRole::Label, c.overlay_quiet_ink);
                    }
                });
            });
            if !lines.is_empty() {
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
                    m.row(c.tooltip_mark_gap, |m| {
                        if row.indent {
                            m.space_x(c.tooltip_swatch_size);
                        }
                        if let Some(paint) = row.swatch {
                            m.swatch(paint.resolve(&kit.tokens), c.tooltip_swatch_size, c.tooltip_swatch_radius);
                        }
                        if let Some(art) = &row.art {
                            m.art(art.clone(), c.tooltip_row_flag_width, c.tooltip_row_flag_height, c.flag_radius);
                        }
                        let (role, ink) = if row.strong { (c.tooltip_value_font, c.overlay_ink) } else { (c.tooltip_font, c.overlay_quiet_ink) };
                        m.label(&row.label, role, ink, false);
                        m.boxed(taffy::Style { margin: taffy::Rect { left: taffy::prelude::length(c.tooltip_value_gap - c.tooltip_mark_gap), right: taffy::prelude::zero(), top: taffy::prelude::zero(), bottom: taffy::prelude::zero() }, align_items: taffy::AlignItems::FLEX_END, ..crate::menu::build::column(0.0) }, |m| {
                            let (text, role, ink) = tip_value(c, &row.value, row.tone);
                            m.text(&text, role, ink);
                            if let Some(hour) = tip.row_hour(row) {
                                m.text(&widget_core::date::format_date_time(hour), TypeRole::Label, c.overlay_quiet_ink);
                            }
                        });
                    });
                }
            });
            if let Some(note) = &tip.note {
                m.space(c.tooltip_row_gap);
                m.wrapped(note, TypeRole::Label, c.overlay_quiet_ink);
            }
        });
    });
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
    let c = kit.c;
    let painter = crate::menu::paint::Painter { cx, c: &c, s: 1.0 };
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
            for origin in [tooltip_origin(c, anchor, None, size, viewport), tooltip_origin_above(c, None, anchor, viewport, size, viewport)] {
                let shown = egui::Rect::from_min_size(origin, size);
                assert!(shown.left() >= edge && shown.right() <= viewport.right() - edge && shown.top() >= edge && shown.bottom() <= viewport.bottom() - edge, "{anchor:?} puts {shown:?} inside the shared edge");
            }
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
        assert_eq!(sheet.origin.0, pointer.x + styles.chrome.tooltip_offset, "beside the pointer, not at the row's far edge");
        assert!(sheet.origin.1 < anchor.top(), "above the hovered row");
        let height = |tip: &Tooltip| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| tooltip(ui.ctx(), &kit, egui::Id::new("measured card"), tip, anchor, within, Some(pointer)));
            out.textures_delta.clear();
            crate::menu::sheets(&ctx).into_iter().find(|sheet| sheet.id == egui::Id::new("measured card")).map(|sheet| sheet.laid.size)
        };
        let short = height(&Tooltip::new("Conquer (Focus)", None, Vec::new(), tip.anchor)).expect("a short card");
        assert_eq!(sheet.laid.size.0, styles.chrome.tooltip_max_width, "a long title fills the card's widest");
        assert!(sheet.laid.size.1 > short.1, "and wraps onto a second line inside it rather than running past its edge: {:?} against {:?}", sheet.laid.size, short);
        assert!(short.0 < styles.chrome.tooltip_max_width, "a short title keeps the card narrow: {short:?}");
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
                title: "Delete page?",
                detail: "Removed.",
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
                heading(ui, &kit, "SettingsHeading");
                button(ui, &kit, Kind::Secondary, Size::Regular, "ActionButton");
                row(ui, &kit, false, "SidebarRow");
                tab(ui, &kit, true, "ActiveTab");
                ui.label(kit.text("1936-01-11 11:00", kit.c.date_font, kit.c.button_ink));
                ui.label(kit.text("1936-08-08 08:00", kit.c.date_font, kit.c.button_ink));
            });
            output.textures_delta.clear();

            let texts = text_shapes(&output.shapes);
            for (needle, role) in [
                ("SettingsHeading", kit.c.heading_font),
                ("ActionButton", kit.c.button_font),
                ("SidebarRow", kit.c.button_font),
                ("ActiveTab", kit.c.tab_font),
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
                        empty_state(ui, &kit, egui::Id::new("centred"), EmptyState { icon: Icon::Map, title: "Somewhere Else", detail: "", action: Some((None, "Bring It Back")), error: false, dashed: false });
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
        styles.chrome.row_height *= compact;
        styles.chrome.row_pad_x *= compact;
        styles.chrome.tab_height *= compact;
        styles.chrome.tab_pad_x *= compact;
        styles.chrome.field_height *= compact;
        styles.chrome.field_pad_x *= compact;
        styles.chrome.icon_button_size *= compact;

        let kit = Kit::new(&tokens, &styles, false);
        let focus_stroke = Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line));

        for kind in ["button", "button_small", "row", "tab", "field", "mark"] {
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
                    "row" => row(ui, &kit, false, "Campaign"),
                    "tab" => tab(ui, &kit, true, "Dark"),
                    "field" => field(ui, &kit, &mut text, "Search", egui::Id::new("density_field")),
                    "mark" => mark(ui, &kit, Mark::Play, "Play", true),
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
                    "row" => row(ui, &kit, false, "Campaign"),
                    "tab" => tab(ui, &kit, true, "Dark"),
                    "field" => field(ui, &kit, &mut text, "Search", egui::Id::new("density_field")),
                    "mark" => mark(ui, &kit, Mark::Play, "Play", true),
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
                "row" => kit.c.row_height,
                "tab" => kit.c.tab_height,
                "field" => kit.c.field_height,
                "mark" => kit.c.icon_button_size,
                _ => unreachable!(),
            };
            assert!(
                (rect.height() - expected_h).abs() <= 0.5,
                "{kind}: height {} must follow compact density token {expected_h}",
                rect.height()
            );
            assert_eq!(rect, interact_rect, "{kind}: paint and pointer bounds must match");

            let rects = rect_shapes(&output.shapes);
            let has_focus_ring = rects.iter().any(|shape| {
                shape.stroke == focus_stroke
                    && (shape.rect.min - rect.min).length() <= 1.0
                    && (shape.rect.max - rect.max).length() <= 1.0
            });
            assert!(
                has_focus_ring,
                "{kind}: focused control must paint focus ring matching bounds {rect:?} and stroke {focus_stroke:?}"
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
