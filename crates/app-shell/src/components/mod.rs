pub mod calendar;
pub mod picker;

use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, RadiusRole, Tokens, TypeRole};
use widget_core::{Art, TipValue, Tone, Tooltip};

use crate::icons::{self, Icon};

pub type ArtTextures = std::collections::BTreeMap<(std::sync::Arc<str>, scene_marks::ArtSize), egui::TextureId>;

pub fn pixels(size: Vec2, pixels_per_point: f32) -> scene_marks::ArtSize {
    let size = size * pixels_per_point;
    [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32]
}

pub fn art_key(handle: &std::sync::Arc<str>, size: Vec2, pixels_per_point: f32) -> (std::sync::Arc<str>, scene_marks::ArtSize) {
    (std::sync::Arc::clone(handle), pixels(size, pixels_per_point))
}

#[derive(Clone, Debug)]
pub struct Kit {
    pub c: ChromeStyle,
    pub tokens: Tokens,
    pub bar: f32,
    pub reduced: bool,
    pub frame: scene_style::FrameStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Regular,
    Small,
}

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
    pub(crate) escape_consumed: bool,
    pub(crate) close_requested: bool,
    pub(crate) keep_open: bool,
}

impl PopoverScope {
    pub(crate) fn opened(just_opened: bool, keyboard: bool) -> Self {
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
    pub danger: bool,
    pub disabled: bool,
    pub reserve_icon_slot: bool,
    pub confirm: Option<Confirmation<'a>>,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            hint: None,
            checked: false,
            danger: false,
            disabled: false,
            reserve_icon_slot: true,
            confirm: None,
        }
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
struct PopoverSession {
    opened_at: f64,
    last_frame: u64,
    opener: Option<egui::Id>,
    size: Vec2,
}

#[derive(Clone, Copy, Debug)]
struct ManagedPopover {
    open: bool,
    changed_at: f64,
    opener: Option<egui::Id>,
}

pub fn colour(tokens: &Tokens, role: ColourRole) -> Color32 {
    let c = tokens.colour(role);
    Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

pub(crate) fn shadow_of(layer: &scene_style::ShadowLayer) -> egui::Shadow {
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

    pub fn busy(&self, ui: &Ui, area: egui::Rect) {
        let f = &self.frame;
        let at = scene_marks::Rect::new(area.min.x, area.min.y, area.max.x, area.max.y);
        let dots = widget_core::states::busy_dots_of(at, f);
        let now = ui.ctx().input(|input| input.time) as f32;
        let ink = self.ink(f.busy_mark);
        for (i, dot) in dots.iter().enumerate() {
            let wave = scene_marks::Wave::between(f.busy_low_opacity, 1.0, widget_core::pose::seconds(f.busy_period_ms)).phased(widget_core::states::busy_phase(i, dots.len()));
            let opacity = if self.reduced { 1.0 } else { wave.at(1.0, now) };
            let rect = egui::Rect::from_min_max(egui::pos2(dot.x0, dot.y0), egui::pos2(dot.x1, dot.y1));
            ui.painter().rect_filled(rect, CornerRadius::same(widget_core::states::busy_dot_radius(*dot).round().clamp(0.0, f32::from(u8::MAX)) as u8), ink.gamma_multiply(opacity));
        }
        if !self.reduced {
            ui.ctx().request_repaint();
        }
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
    ui.painter().rect_stroke(rect, radius, Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line)), StrokeKind::Outside);
}

fn focus_ring_inset(ui: &Ui, kit: &Kit, rect: egui::Rect, radius: CornerRadius) {
    ui.painter().rect_stroke(rect, radius, Stroke::new(kit.c.focus_stroke, kit.ink(kit.c.focus_line)), StrokeKind::Inside);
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
pub(crate) enum Overlay {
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

pub(crate) fn record_active(ctx: &egui::Context, id: egui::Id, open: Option<Overlay>) {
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

pub fn uncovered(mut shown: egui::Rect, covers: impl IntoIterator<Item = egui::Rect>) -> Option<egui::Rect> {
    for cover in covers {
        if !shown.intersect(cover).is_positive() {
            continue;
        }
        let tall = cover.top() <= shown.top() && cover.bottom() >= shown.bottom();
        let wide = cover.left() <= shown.left() && cover.right() >= shown.right();
        let parts = [
            (tall, egui::Rect::from_min_max(shown.min, egui::pos2(cover.left(), shown.bottom()))),
            (tall, egui::Rect::from_min_max(egui::pos2(cover.right(), shown.top()), shown.max)),
            (wide, egui::Rect::from_min_max(shown.min, egui::pos2(shown.right(), cover.top()))),
            (wide, egui::Rect::from_min_max(egui::pos2(shown.left(), cover.bottom()), shown.max)),
        ];
        shown = parts.into_iter().filter(|(spans, part)| *spans && part.is_positive()).map(|(_, part)| part).max_by(|a, b| a.area().total_cmp(&b.area()))?;
    }
    Some(shown)
}

pub fn uncovered_clip(ui: &Ui, rect: egui::Rect) -> egui::Rect {
    let ctx = ui.ctx();
    let layer = ui.layer_id();
    let screen = ctx.content_rect();
    let list = active(ctx);
    let covers: Vec<egui::Rect> = ctx.memory(|memory| {
        let order: Vec<egui::LayerId> = memory.layer_ids().collect();
        let rank = |at: egui::LayerId| (at.order, order.iter().position(|seen| *seen == at));
        list.iter()
            .filter_map(|entry| {
                let over = order.iter().copied().find(|seen| seen.id == entry.id)?;
                if over == layer || rank(over) <= rank(layer) {
                    return None;
                }
                match entry.overlay {
                    Overlay::Modal => Some(screen),
                    Overlay::Popover => memory.area_rect(entry.id),
                }
            })
            .collect()
    });
    uncovered(ui.clip_rect().intersect(rect), covers).unwrap_or(egui::Rect::NOTHING)
}

pub fn put_uncovered(ui: &mut Ui, rect: egui::Rect, widget: impl egui::Widget) -> Response {
    let clip = uncovered_clip(ui, rect);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)), |ui| {
        ui.set_clip_rect(clip);
        ui.add(widget)
    })
    .inner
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
    ctx.data_mut(|data| data.remove::<PopoverSession>(id.with("popover session")));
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

pub fn popover_motion_out(ctx: &egui::Context, id: egui::Id, kit: &Kit) -> Option<(f32, f32)> {
    let state = managed_map(ctx).into_iter().find(|(entry, _)| *entry == id).map(|(_, state)| state)?;
    if state.open {
        return None;
    }
    let duration = f64::from(kit.tokens.motion.overlay_out.seconds());
    if kit.reduced || duration <= 0.0 {
        set_managed(ctx, id, None);
        return None;
    }
    let now = ctx.input(|input| input.time);
    let elapsed = (now - state.changed_at).max(0.0);
    if elapsed >= duration {
        set_managed(ctx, id, None);
        return None;
    }
    let eased = kit.tokens.motion.overlay_out.progress(elapsed as f32);
    ctx.request_repaint();
    Some((1.0 - eased, -kit.c.popover_out_offset * eased))
}

pub fn popover<R>(ctx: &egui::Context, kit: &Kit, config: PopoverConfig<'_>, add: impl FnOnce(&mut Ui, &mut PopoverScope, &Kit) -> R) -> PopoverResponse<R> {
    let c = &kit.c;
    let frame_nr = ctx.cumulative_frame_nr();
    let now = ctx.input(|input| input.time);
    let session_key = config.id.with("popover session");
    let previous = ctx.data(|data| data.get_temp::<PopoverSession>(session_key));
    let just_opened = previous.is_none_or(|s| s.last_frame.saturating_add(1) < frame_nr);
    let opener = if just_opened {
        config.opener.or_else(|| ctx.memory(|memory| memory.focused()))
    } else {
        previous.and_then(|s| s.opener).or(config.opener)
    };
    let opened_at = if just_opened { now } else { previous.map_or(now, |s| s.opened_at) };
    let estimated_w = config.width.or(config.min_width).unwrap_or(c.menu_width);
    let estimated_size = previous.filter(|_| !just_opened).map_or(Vec2::new(estimated_w, c.popover_initial_extent), |s| s.size);
    let viewport = ctx.content_rect();
    let base_pos = popover_placement(c, config.anchor, estimated_size, viewport, config.align);
    let in_seconds = f64::from(kit.tokens.motion.overlay_in.seconds());
    let (opacity, offset_y) = if kit.reduced || in_seconds <= 0.0 {
        (1.0, 0.0)
    } else {
        let elapsed = (now - opened_at).max(0.0);
        if elapsed < in_seconds {
            ctx.request_repaint();
            let eased = kit.tokens.motion.overlay_in.progress(elapsed as f32);
            (eased, -c.popover_in_offset * (1.0 - eased))
        } else {
            (1.0, 0.0)
        }
    };
    let pos = egui::pos2(base_pos.x, base_pos.y + offset_y);
    let mut plate = overlay_plate(kit, config.level);
    if let Some(pad) = config.padding {
        plate = plate.inner_margin(Kit::margin(pad.x, pad.y));
    }
    let mut scope = PopoverScope { just_opened, keyboard: keyboard_led(ctx), autofocused: false, escape_consumed: false, close_requested: false, keep_open: false };
    let area = egui::Area::new(config.id)
        .order(config.order)
        .fixed_pos(pos)
        .constrain(false)
        .show(ctx, |ui| {
            ui.multiply_opacity(opacity);
            if !config.label.is_empty() {
                ctx.accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::Dialog);
                    node.set_label(config.label);
                });
            }
            let max_w = (viewport.width() - c.popover_edge - c.popover_edge).max(c.popover_min_size);
            let max_h = config.max_height.unwrap_or_else(|| (viewport.height() - c.popover_edge - c.popover_edge).max(c.popover_min_size));
            floating(ui, kit, plate, |ui, kit| {
                ui.set_max_width(max_w);
                ui.set_max_height(max_h);
                if let Some(width) = config.width {
                    let inner_w = (width - f32::from(plate.inner_margin.left) - f32::from(plate.inner_margin.right)).max(c.popover_min_inner_width);
                    ui.set_width(inner_w.min(max_w));
                } else if let Some(min_width) = config.min_width {
                    let inner_w = (min_width - f32::from(plate.inner_margin.left) - f32::from(plate.inner_margin.right)).max(c.popover_min_inner_width);
                    ui.set_min_width(inner_w.min(max_w));
                }
                add(ui, &mut scope, kit)
            })
        });
    let rect = area.response.rect;
    let measured = rect.size();
    if (measured.x - estimated_size.x).abs() > 1.0 || (measured.y - estimated_size.y).abs() > 1.0 {
        ctx.request_repaint();
    }
    let escape = !scope.escape_consumed && ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let outside_click = !just_opened
        && !scope.keep_open
        && ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pt| !rect.contains(pt) && !config.anchor.rect.contains(pt))
        });
    let close_reason = if scope.close_requested {
        Some(CloseReason::Programmatic)
    } else if escape {
        Some(CloseReason::Escape)
    } else if outside_click {
        Some(CloseReason::OutsideClick)
    } else {
        None
    };
    let closed = close_reason.is_some();
    if closed {
        ctx.data_mut(|data| data.remove::<PopoverSession>(session_key));
        record_active_popover(ctx, config.id, false);
        if close_reason != Some(CloseReason::OutsideClick)
            && keyboard_led(ctx)
            && let Some(target) = opener
        {
            ctx.memory_mut(|memory| memory.request_focus(target));
        }
    } else {
        ctx.data_mut(|data| {
            data.insert_temp(session_key, PopoverSession { opened_at, last_frame: frame_nr, opener, size: measured });
        });
        record_active_popover(ctx, config.id, true);
    }
    PopoverResponse { inner: area.inner, rect, closed, close_reason }
}

pub fn popover_heading(ui: &mut Ui, kit: &Kit, title: &str, actions: PopoverHeadingActions<'_>) -> PopoverHeadingOutcome {
    let c = &kit.c;
    let mut out = PopoverHeadingOutcome::default();
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), c.popover_heading_height), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = c.menu_item_gap;
        if popover_icon_action(ui, kit, Icon::Close, actions.close, false).clicked() {
            out.close = true;
        }
        if let Some(delete_label) = actions.delete {
            let delete = popover_icon_action(ui, kit, Icon::Trash, delete_label, true);
            let wanted = egui::Id::new(FOCUS_DELETE);
            if ui.ctx().data(|data| data.get_temp::<bool>(wanted)).unwrap_or(false) {
                if delete.has_focus() {
                    ui.ctx().data_mut(|data| data.remove::<bool>(wanted));
                } else {
                    delete.request_focus();
                }
            }
            out.delete = delete.clicked();
        }
        if let Some(reset_label) = actions.reset
            && popover_reset_button(ui, kit, reset_label).clicked()
        {
            out.reset = true;
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(kit.text(title, c.heading_font, c.overlay_ink));
        });
    });
    ui.add_space(c.popover_gap);
    out
}

fn popover_icon_action(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str, danger: bool) -> Response {
    let c = &kit.c;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(c.popover_action_size), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let active = response.hovered() || response.has_focus();
    let radius = kit.radius(c.chip_radius);
    let fill = if !active {
        Color32::TRANSPARENT
    } else if danger {
        kit.faded(c.danger_band, c.danger_opacity)
    } else if response.is_pointer_button_down_on() {
        kit.ink(c.button_press_band)
    } else {
        kit.ink(c.row_hover_band)
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        focus_ring(ui, kit, rect, radius);
    }
    let ink = if danger && active {
        kit.ink(c.negative_ink)
    } else if active {
        kit.ink(c.overlay_ink)
    } else {
        kit.ink(c.overlay_quiet_ink)
    };
    let box_ = egui::Rect::from_center_size(rect.center(), Vec2::splat(c.menu_icon_size));
    icons::paint(ui.painter(), box_, icon, ink);
    on_hover_tooltip(response, kit, label, false)
}

fn popover_reset_button(ui: &mut Ui, kit: &Kit, label: &str) -> Response {
    let c = &kit.c;
    let text = kit.text("Reset", TypeRole::Ui, c.overlay_quiet_ink);
    let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default);
    let width = (c.popover_reset_pad_x + c.popover_reset_pad_x + c.popover_icon_slot + c.popover_reset_gap + galley.size().x).ceil();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, c.popover_reset_height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let active = response.hovered() || response.has_focus();
    let radius = kit.radius(c.chip_radius);
    if active {
        let fill = if response.is_pointer_button_down_on() { kit.ink(c.button_press_band) } else { kit.ink(c.row_hover_band) };
        ui.painter().rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        focus_ring(ui, kit, rect, radius);
    }
    let ink = if active { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + c.popover_reset_pad_x + f32::midpoint(c.popover_icon_slot, 0.0), rect.center().y),
        Vec2::splat(c.popover_small_icon_size),
    );
    icons::paint(ui.painter(), icon_rect, Icon::Refresh, ink);
    let text_pos = egui::pos2(icon_rect.right() + c.popover_reset_gap, rect.center().y - f32::midpoint(galley.size().y, 0.0));
    ui.painter().galley(text_pos, galley, ink);
    on_hover_tooltip(response, kit, label, false)
}

pub fn menu_separator(ui: &mut Ui, kit: &Kit) {
    let c = &kit.c;
    ui.add_space(c.menu_separator_pad_y);
    let width = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, c.control_stroke), Sense::hover());
    let line = egui::Rect::from_min_max(egui::pos2(rect.left() + c.menu_separator_inset_x, rect.top()), egui::pos2((rect.right() - c.menu_separator_inset_x).max(rect.left()), rect.bottom()));
    ui.painter().rect_filled(line, CornerRadius::ZERO, kit.ink(c.divider_line));
    ui.add_space(c.menu_separator_pad_y);
}

pub fn menu_row(ui: &mut Ui, kit: &Kit, item: &MenuItem<'_>) -> Response {
    let c = &kit.c;
    let width = ui.available_width().max(c.popover_min_size);
    let has_slot = item.icon.is_some() || item.reserve_icon_slot;
    let left_offset = c.menu_row_pad_x + if has_slot { c.menu_icon_size + c.menu_row_gap } else { 0.0 };
    let right_offset = c.menu_row_pad_x + if item.checked { c.menu_icon_size + c.menu_row_gap } else { 0.0 };
    let text_max = (width - left_offset - right_offset).max(c.menu_row_text_min_width);
    let base_ink = if item.danger { kit.ink(c.negative_ink) } else { kit.ink(c.row_ink) };
    let title_ink = if item.disabled { base_ink.gamma_multiply(c.disabled_opacity) } else { base_ink };
    let icon_base = if item.danger { kit.ink(c.negative_ink) } else { kit.ink(c.overlay_quiet_ink) };
    let icon_ink = if item.disabled { icon_base.gamma_multiply(c.disabled_opacity) } else { icon_base };
    let hint_ink = kit.ink(c.overlay_quiet_ink);
    let title_galley = ui.painter().layout(item.label.to_owned(), kit.font(TypeRole::Body), title_ink, text_max);
    let hint_galley = item.hint.map(|hint| ui.painter().layout(hint.to_owned(), kit.font(TypeRole::Label), hint_ink, text_max));
    let text_h = title_galley.size().y + hint_galley.as_ref().map_or(0.0, |g| c.menu_item_gap + g.size().y);
    let height = (text_h + c.menu_row_pad_y + c.menu_row_pad_y).max(c.menu_row_min_height);
    let sense = if item.disabled { Sense::hover() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, !item.disabled, item.label);
        info.selected = item.checked.then_some(true);
        info
    });
    let radius = kit.radius(c.chip_radius);
    let active = !item.disabled && (response.hovered() || response.has_focus());
    let fill = if active && item.danger {
        kit.faded(c.danger_band, c.danger_opacity)
    } else if active {
        kit.ink(c.row_hover_band)
    } else if item.checked {
        kit.ink(c.row_selected_band)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, radius, fill);
    }
    if !item.disabled && response.has_focus() {
        focus_ring_inset(ui, kit, rect, radius);
    }
    if let Some(icon) = item.icon {
        let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + c.menu_row_pad_x + f32::midpoint(c.menu_icon_size, 0.0), rect.center().y), Vec2::splat(c.menu_icon_size));
        icons::paint(ui.painter(), icon_rect, icon, icon_ink);
    }
    let title_h = title_galley.size().y;
    let text_y = rect.center().y - f32::midpoint(text_h, 0.0);
    ui.painter().galley(egui::pos2(rect.left() + left_offset, text_y), title_galley, title_ink);
    if let Some(hint) = hint_galley {
        ui.painter().galley(egui::pos2(rect.left() + left_offset, text_y + title_h + c.menu_item_gap), hint, hint_ink);
    }
    if item.checked {
        let check_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - c.menu_row_pad_x - f32::midpoint(c.menu_icon_size, 0.0), rect.center().y), Vec2::splat(c.menu_icon_size));
        icons::paint(ui.painter(), check_rect, Icon::Check, kit.ink(c.primary_band));
    }
    response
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
            if item.danger && index > 0 && !items[index - 1].danger {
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
    let below = anchor.bottom() + c.popover_gap;
    let top = if below + size.y <= viewport.bottom() - edge {
        below
    } else {
        (anchor.top() - size.y - c.popover_gap).max(viewport.top() + edge)
    };
    let ideal_left = anchor.center().x - f32::midpoint(size.x, 0.0);
    let left = ideal_left.clamp(viewport.left() + edge, (viewport.right() - size.x - edge).max(viewport.left() + edge));
    egui::pos2(left, top)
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
    let shape = crate::menu::Surface { id, label: "", order: egui::Order::Tooltip, padding: Vec2::new(c.text_tooltip_pad_x, pad_y), width: None, min_width: 0.0, max_height: None, interactable: false, scrim: false, radius: c.overlay_radius };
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
    let moved = response.ctx.input(|input| input.pointer.delta() != Vec2::ZERO);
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

pub fn button(ui: &mut Ui, kit: &Kit, kind: Kind, size: Size, label: &str) -> Response {
    let c = &kit.c;
    let (band, ink) = match kind {
        Kind::Primary => (kit.ink(c.primary_band), kit.ink(c.primary_ink)),
        Kind::Secondary => (kit.ink(c.button_band), kit.ink(c.button_ink)),
        Kind::Quiet => (Color32::TRANSPARENT, kit.ink(c.quiet_ink)),
        Kind::Danger => (kit.faded(c.danger_band, c.danger_opacity), kit.ink(c.danger_ink)),
    };
    let (height, pad) = match size {
        Size::Regular => (c.button_height, c.button_pad_x),
        Size::Small => (c.button_small_height, c.button_small_pad_x),
    };
    let line = if kind == Kind::Secondary { Stroke::new(c.control_stroke, kit.ink(c.control_line)) } else { Stroke::NONE };
    let radius = kit.radius(c.chip_radius);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(pad, 0.0);
            ui.spacing_mut().interact_size = Vec2::new(height, height);
            ui.add(egui::Button::new(kit.weighted(label, c.button_font, ink)).wrap_mode(egui::TextWrapMode::Extend).fill(band).stroke(line).corner_radius(radius).min_size(Vec2::new(height, height)))
        })
        .inner;
    if response.has_focus() {
        focus_ring(ui, kit, response.rect, radius);
    }
    response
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

pub fn switch(ui: &mut Ui, kit: &Kit, on: &mut bool, label: &str) -> Response {
    let c = &kit.c;
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(c.switch_width, c.switch_height), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, label));
    let radius = kit.radius(c.round_radius);
    let (fill, stroke) = if *on {
        (kit.ink(c.switch_on_band), Stroke::NONE)
    } else {
        let band = if response.hovered() || response.has_focus() { c.button_hover_band } else { c.switch_band };
        (kit.ink(band), Stroke::new(c.control_stroke, kit.ink(c.switch_line)))
    };
    ui.painter().rect(rect, radius, fill, stroke, StrokeKind::Inside);
    let duration = if kit.reduced { 0.0 } else { kit.tokens.motion.hover.seconds() };
    let progress = ui.ctx().animate_bool_with_time(response.id, *on, duration);
    let knob_radius = f32::midpoint(c.switch_knob_size, 0.0);
    let left_x = rect.left() + c.switch_knob_inset + knob_radius;
    let right_x = rect.right() - c.switch_knob_inset - knob_radius;
    let knob_x = left_x + (right_x - left_x) * progress;
    ui.painter().circle_filled(egui::pos2(knob_x, rect.center().y), knob_radius, kit.ink(c.switch_knob_tint));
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
            let estimated = egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), c.field_height));
            let clip = uncovered_clip(ui, estimated);
            ui.set_clip_rect(clip);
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

pub fn tabs<R>(ui: &mut Ui, kit: &Kit, add: impl FnOnce(&mut Ui) -> R) -> R {
    kit.track()
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = kit.c.tab_gap;
            ui.horizontal(add).inner
        })
        .inner
}

pub fn heading(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.heading_font, kit.c.overlay_ink))
}

pub fn group(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.group_font, kit.c.group_ink))
}

pub fn modal<R>(ctx: &egui::Context, kit: &Kit, id: &str, add: impl FnOnce(&mut Ui, &Kit) -> R) -> egui::ModalResponse<R> {
    let c = &kit.c;
    let frame = overlay_plate(kit, SurfaceLevel::Window).inner_margin(Kit::margin(c.modal_pad_x, c.modal_pad_y));
    egui::Modal::new(egui::Id::new(id)).frame(egui::Frame::NONE).backdrop_color(kit.faded(c.scrim_band, c.scrim_opacity)).show(ctx, |ui| {
        floating(ui, kit, frame, |ui, kit| {
            ui.set_max_width(c.modal_width);
            add(ui, kit)
        })
    })
}

pub fn modal_window<R>(ctx: &egui::Context, kit: &Kit, id: &str, label: &str, size: Vec2, add: impl FnOnce(&mut Ui, &Kit) -> R) -> egui::ModalResponse<R> {
    let c = &kit.c;
    let frame = overlay_plate(kit, SurfaceLevel::Window);
    egui::Modal::new(egui::Id::new(id)).frame(egui::Frame::NONE).backdrop_color(kit.faded(c.scrim_band, c.scrim_opacity)).show(ctx, |ui| {
        if !label.is_empty() {
            ctx.accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(label);
            });
        }
        floating(ui, kit, frame, |ui, kit| {
            ui.set_width(size.x);
            ui.set_min_size(size);
            ui.set_max_size(size);
            add(ui, kit)
        })
    })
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

pub fn accent_notice(ui: &mut Ui, kit: &Kit, icon: Icon, text: &str) {
    let c = &kit.c;
    egui::Frame::new()
        .fill(kit.ink(c.placeholder_band))
        .stroke(Stroke::new(c.control_stroke, kit.faded(c.guide_line, c.edit_line_opacity)))
        .corner_radius(kit.radius(c.control_radius))
        .inner_margin(Kit::margin(c.settings_row_pad_x, c.settings_row_pad_y))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = c.notice_gap;
                icons::draw(ui, c.menu_icon_size, icon, kit.ink(c.guide_line));
                ui.add(egui::Label::new(kit.text(text, TypeRole::Body, c.overlay_ink)).wrap());
            });
        });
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
        egui::Frame::new().inner_margin(Kit::insets(left_pad, left_pad, 0.0, c.empty_page_pad_y)).show(ui, |ui| {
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
    });
    if prev_h.is_none_or(|was| (was - measured).abs() > 1.0) && measured > 0.0 {
        ctx.data_mut(|data| data.insert_temp(height_key, measured));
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

fn tip_value(kit: &Kit, value: &TipValue, tone: Tone) -> RichText {
    let c = &kit.c;
    let toned = match tone {
        Tone::Default => c.overlay_ink,
        Tone::Positive => c.positive_ink,
        Tone::Negative => c.negative_ink,
        Tone::Muted => c.overlay_quiet_ink,
    };
    match crate::details::layout::value_text(value) {
        (text, true) => kit.weighted(text, c.tooltip_font, kit.ink(c.overlay_quiet_ink)),
        (text, false) => kit.weighted(text, if tone == Tone::Muted { c.tooltip_font } else { c.tooltip_value_font }, kit.ink(toned)),
    }
}

fn picture(ui: &mut Ui, kit: &Kit, art: &Art, size: Vec2, shown: &dyn Fn(&Art, Vec2) -> Option<egui::TextureId>) {
    let c = &kit.c;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let radius = CornerRadius::same(1);
    let quiet = kit.ink(c.overlay_quiet_ink);
    match shown(art, size) {
        Some(texture) => {
            ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))));
        }
        None => {
            let galley = ui.painter().layout_job(egui::text::LayoutJob::single_section(art.short.to_string(), crate::style::text_format(&kit.tokens, TypeRole::Micro, quiet)));
            if galley.size().x <= rect.width() {
                ui.painter().galley(egui::Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, quiet);
            }
        }
    }
    ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.overlay_line)), StrokeKind::Inside);
}

struct Row {
    label: RichText,
    label_width: f32,
    marks: f32,
    line: f32,
    value: Vec<RichText>,
    value_width: f32,
}

fn tip_row(ui: &Ui, kit: &Kit, tip: &Tooltip, row: &widget_core::TipRow) -> Row {
    let c = &kit.c;
    let quiet = kit.ink(c.overlay_quiet_ink);
    let size = |text: &RichText| egui::WidgetText::from(text.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default).size();
    let label = if row.strong { kit.weighted(&row.label, c.tooltip_value_font, kit.ink(c.overlay_ink)) } else { kit.weighted(&row.label, c.tooltip_font, quiet) };
    crate::missing::met_value(&row.label, &row.value, row.hour.or(tip.hour));
    let mut value = vec![tip_value(kit, &row.value, row.tone)];
    value.extend(tip.row_hour(row).map(|hour| kit.weighted(widget_core::date::format_date_time(hour), TypeRole::Label, quiet)));
    let step = c.tooltip_mark_gap;
    let marks = [row.indent.then_some(c.tooltip_swatch_size), row.swatch.map(|_| c.tooltip_swatch_size), row.art.as_ref().map(|_| c.tooltip_row_flag_width)].into_iter().flatten().map(|w| w + step).sum();
    let measured = size(&label);
    Row { value_width: value.iter().map(|v| size(v).x).fold(0.0, f32::max), label_width: measured.x, line: measured.y, marks, label, value }
}

pub fn tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, tip: &Tooltip, anchor: egui::Rect, shown: &dyn Fn(&Art, Vec2) -> Option<egui::TextureId>) {
    let c = &kit.c;
    let at = match ctx.pointer_hover_pos().filter(|p| anchor.contains(*p)) {
        Some(p) => p + Vec2::splat(c.tooltip_offset),
        None => egui::pos2(anchor.right() + c.tooltip_offset, anchor.top()),
    };
    let whole = |v: f32| v.round().clamp(0.0, f32::from(u8::MAX)) as u8;
    let frame = overlay_plate(kit, SurfaceLevel::Tooltip)
        .corner_radius(kit.radius(c.tooltip_radius))
        .inner_margin(Kit::margin(c.tooltip_pad_x, c.tooltip_pad_y));
    let quiet = kit.ink(c.overlay_quiet_ink);
    egui::Area::new(id).order(egui::Order::Tooltip).fixed_pos(at).constrain(true).interactable(false).show(ctx, |ui| {
        floating(ui, kit, frame, |ui, kit| {
            ui.set_max_width(c.tooltip_max_width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing.y = c.tooltip_row_gap;
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = c.tooltip_head_gap;
                if let Some(art) = &tip.art {
                    picture(ui, kit, art, Vec2::new(c.tooltip_flag_width, c.tooltip_flag_height), shown);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(kit.weighted(&tip.title, c.tooltip_title_font, kit.ink(c.overlay_ink)));
                    if let Some(hour) = tip.hour {
                        ui.label(kit.weighted(widget_core::date::format_date_time(hour), TypeRole::Label, quiet));
                    }
                    if tip.pinned {
                        ui.label(kit.weighted(widget_core::tooltip::PINNED, TypeRole::Label, quiet));
                    }
                });
            });
            ui.add_space(c.tooltip_mark_gap);
            let heading = ui.min_rect().width();
            let lines = tip.lines();
            let rows: Vec<Row> = lines.iter().map(|row| tip_row(ui, kit, tip, row)).collect();
            let width = rows.iter().map(|r| r.marks + r.label_width + c.tooltip_value_gap + r.value_width).fold(heading, f32::max);
            for (row, shown_row) in lines.iter().zip(rows) {
                if row.divider {
                    ui.add_space(c.tooltip_mark_gap);
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, c.control_stroke), Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, kit.ink(c.overlay_line));
                    ui.add_space(c.tooltip_mark_gap);
                }
                ui.scope(|ui| {
                    ui.set_max_width(width);
                    ui.horizontal(|ui| {
                        ui.set_min_width(width);
                        ui.set_min_height(shown_row.line);
                        ui.spacing_mut().item_spacing.x = c.tooltip_mark_gap;
                        if row.indent {
                            ui.add_space(c.tooltip_swatch_size + c.tooltip_mark_gap);
                        }
                        if let Some(paint) = row.swatch {
                            let [r, g, b, a] = paint.resolve(&kit.tokens).0.to_le_bytes();
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(c.tooltip_swatch_size), Sense::hover());
                            ui.painter().rect_filled(rect, CornerRadius::same(whole(c.tooltip_swatch_radius)), Color32::from_rgba_unmultiplied(r, g, b, a));
                        }
                        if let Some(art) = &row.art {
                            picture(ui, kit, art, Vec2::new(c.tooltip_row_flag_width, c.tooltip_row_flag_height), shown);
                        }
                        ui.label(shown_row.label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for line in shown_row.value {
                                    ui.label(line);
                                }
                            });
                        });
                    });
                });
            }
            if let Some(note) = &tip.note {
                ui.label(kit.weighted(note, TypeRole::Label, quiet));
            }
        });
    });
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
    fn a_field_under_an_overlay_keeps_only_the_band_the_overlay_leaves_whole_or_hides() {
        let field = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(300.0, 130.0));
        let at = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
        assert_eq!(uncovered(field, []), Some(field), "with nothing over it a field shows whole");
        assert_eq!(uncovered(field, [at(400.0, 0.0, 500.0, 500.0)]), Some(field), "an overlay beside it leaves it whole");
        assert_eq!(uncovered(field, [at(0.0, 0.0, 1000.0, 1000.0)]), None, "a modal's scrim hides it");
        assert_eq!(uncovered(field, [at(220.0, 50.0, 400.0, 300.0)]), Some(at(100.0, 100.0, 220.0, 130.0)), "a menu over its right end leaves its left part");
        assert_eq!(uncovered(field, [at(0.0, 50.0, 140.0, 300.0)]), Some(at(140.0, 100.0, 300.0, 130.0)), "a menu over its left end leaves its right part");
        assert_eq!(uncovered(field, [at(150.0, 50.0, 180.0, 300.0)]), Some(at(180.0, 100.0, 300.0, 130.0)), "a menu across its middle leaves the larger side");
        assert_eq!(uncovered(field, [at(50.0, 120.0, 400.0, 300.0)]), Some(at(100.0, 100.0, 300.0, 120.0)), "a menu over its lower edge leaves the band above");
        assert_eq!(uncovered(field, [at(250.0, 120.0, 400.0, 300.0)]), None, "a menu over one corner hides it rather than draw over the menu");
        assert_eq!(uncovered(field, [at(220.0, 50.0, 400.0, 300.0), at(0.0, 50.0, 140.0, 300.0)]), Some(at(140.0, 100.0, 220.0, 130.0)), "two menus each take their end");
    }

    #[test]
    fn popover_autofocuses_and_escape_restores_focus_to_opener() {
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
        let mut opener_id = None;
        let mut field_id = None;
        let mut text = String::new();
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            opener_id = Some(button(ui, &kit, Kind::Secondary, Size::Small, "Open").id);
        });
        out.textures_delta.clear();
        let opener = opener_id.unwrap();
        ctx.memory_mut(|memory| memory.request_focus(opener));
        let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(200.0, 40.0), egui::vec2(80.0, 24.0)));
        let pop_id = egui::Id::new("test_popover");
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let _ = button(ui, &kit, Kind::Secondary, Size::Small, "Open");
            let res = popover(ui.ctx(), &kit, PopoverConfig::new(pop_id, anchor, "Test").opener(Some(opener)), |ui, scope, kit| {
                let f = field(ui, kit, &mut text, "Search", egui::Id::new("pop_field"));
                scope.autofocus(&f);
                field_id = Some(f.id);
            });
            assert!(!res.closed);
        });
        out.textures_delta.clear();
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let _ = button(ui, &kit, Kind::Secondary, Size::Small, "Open");
            let res = popover(ui.ctx(), &kit, PopoverConfig::new(pop_id, anchor, "Test").opener(Some(opener)), |ui, scope, kit| {
                let f = field(ui, kit, &mut text, "Search", egui::Id::new("pop_field"));
                scope.autofocus(&f);
            });
            assert!(!res.closed);
        });
        out.textures_delta.clear();
        assert_eq!(ctx.memory(|memory| memory.focused()), field_id);

        let mut esc_input = raw.clone();
        esc_input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut closed_reason = None;
        let mut out = ctx.run_ui(esc_input, |ui| {
            let _ = button(ui, &kit, Kind::Secondary, Size::Small, "Open");
            let res = popover(ui.ctx(), &kit, PopoverConfig::new(pop_id, anchor, "Test").opener(Some(opener)), |ui, scope, kit| {
                let f = field(ui, kit, &mut text, "Search", egui::Id::new("pop_field"));
                scope.autofocus(&f);
            });
            closed_reason = res.close_reason;
        });
        out.textures_delta.clear();
        assert_eq!(closed_reason, Some(CloseReason::Escape));
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = button(ui, &kit, Kind::Secondary, Size::Small, "Open");
        });
        out.textures_delta.clear();
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(opener));
    }

    #[test]
    fn a_menu_opened_by_the_pointer_focuses_no_row_until_a_key_moves_in_it_and_one_opened_by_a_key_focuses_its_row() {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let kit = Kit::new(&tokens, &styles, true);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let key = |key: egui::Key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let press = egui::Event::PointerButton { pos: egui::pos2(10.0, 10.0), button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
        let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(200.0, 40.0), egui::vec2(80.0, 24.0)));
        let frame = |events: Vec<egui::Event>, pop: Option<egui::Id>| {
            let mut rows = Vec::new();
            note_input(&ctx, &events);
            let mut out = ctx.run_ui(egui::RawInput { events, ..raw.clone() }, |ui| {
                if let Some(pop) = pop {
                    popover(ui.ctx(), &kit, PopoverConfig::new(pop, anchor, "Menu"), |ui, scope, kit| {
                        rows = ["Live", "Pin To A Date…"].map(|label| menu_row(ui, kit, &MenuItem::new(label)).id).to_vec();
                        scope.autofocus(&menu_row(ui, kit, &MenuItem::new("Last")));
                        menu_keys(ui.ctx(), &rows);
                    });
                }
            });
            out.textures_delta.clear();
            rows
        };
        let pointer = egui::Id::new("opened by pointer");
        frame(vec![press], None);
        frame(Vec::new(), Some(pointer));
        frame(Vec::new(), Some(pointer));
        assert_eq!(ctx.memory(|memory| memory.focused()), None, "a menu opened by the pointer focuses no row, so none draws a focus ring");
        let rows = frame(vec![key(egui::Key::ArrowDown)], Some(pointer));
        frame(Vec::new(), Some(pointer));
        assert!(ctx.memory(|memory| memory.focused()).is_some_and(|id| rows.contains(&id)), "a key moves focus into the menu's rows");
        let keyed = egui::Id::new("opened by a key");
        frame(vec![key(egui::Key::Enter)], None);
        frame(Vec::new(), Some(keyed));
        frame(Vec::new(), Some(keyed));
        assert!(ctx.memory(|memory| memory.focused()).is_some_and(|id| !rows.contains(&id)), "a menu opened by a key focuses its chosen row");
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
