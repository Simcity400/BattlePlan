use egui::{Align, Color32, FontFamily, Id, Layout as Flow, Painter, Rect, Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType};
use scene_style::{ChromeStyle, FamilyStyles, FrameStyle, RadiusRole, SpaceRole, Tokens, TypeRole};

use crate::button::{Kind, Size, button};
use crate::text::{colour, radius, styled_text};

pub const DETAILS: &str = "Details";
pub(crate) const HIDE_DETAILS: &str = "Hide Details";
pub const COPY_DETAILS: &str = "Copy Details";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    Quiet,
    Busy,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Plate,
    Card,
    Inline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Action,
    Details,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status<'a> {
    pub tone: Tone,
    pub title: &'a str,
    pub quantity: Option<&'a str>,
    pub action: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub details: Option<&'a str>,
}

fn given(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|text| !text.is_empty())
}

impl<'a> Status<'a> {
    pub const fn new(tone: Tone, title: &'a str) -> Self {
        Self { tone, title, quantity: None, action: None, reason: None, details: None }
    }

    pub const fn failed(title: &'a str) -> Self {
        Self::new(Tone::Error, title)
    }

    pub fn quantity(self, quantity: &'a str) -> Self {
        Self { quantity: given(quantity), ..self }
    }

    pub fn action(self, action: &'a str) -> Self {
        Self { action: given(action), ..self }
    }

    pub fn reason(self, reason: &'a str) -> Self {
        Self { reason: given(reason), ..self }
    }

    pub fn details(self, details: &'a str) -> Self {
        Self { details: given(details), ..self }
    }

    pub fn spoken(&self) -> String {
        match self.quantity {
            Some(quantity) => format!("{}, {quantity}", self.title),
            None => self.title.to_owned(),
        }
    }
}

fn plain(text: &str) -> bool {
    let bare = text.trim().trim_end_matches(['.', '!', '?']);
    let dotted = bare.as_bytes().windows(2).any(|pair| pair[0] == b'.' && pair[1].is_ascii_alphabetic());
    bare.chars().next().is_some_and(char::is_uppercase) && bare.contains(' ') && !bare.contains(['\\', '/', ':', '(', ')', '[', ']']) && !dotted
}

pub fn short_reason(technical: &str) -> Option<&str> {
    let first = technical.lines().next().unwrap_or(technical).trim();
    if plain(first) {
        return Some(first);
    }
    first.split_once(": ").map(|(head, _)| head.trim()).filter(|head| plain(head))
}

pub(crate) fn io_cause(error: &std::io::Error) -> Option<&'static str> {
    use std::io::ErrorKind;
    match (error.kind(), error.raw_os_error()) {
        (_, Some(32 | 33)) => Some("Another program is using the file."),
        (ErrorKind::PermissionDenied, _) => Some("Windows denied access to the file."),
        (ErrorKind::NotFound, _) => Some("The file or its folder isn’t there."),
        (ErrorKind::StorageFull, _) | (_, Some(39 | 112)) => Some("The drive is full."),
        (ErrorKind::ReadOnlyFilesystem, _) | (_, Some(19)) => Some("The drive is read-only."),
        _ => None,
    }
}

pub fn explained(error: &std::io::Error) -> String {
    match io_cause(error) {
        Some(cause) => format!("{cause}\n{error}"),
        None => error.to_string(),
    }
}

pub fn failure<'a>(title: &'a str, action: &'a str, technical: &'a str) -> Status<'a> {
    let reason = short_reason(technical);
    let shown = Status::failed(title).action(action);
    let shown = match reason {
        Some(reason) => shown.reason(reason),
        None => shown,
    };
    if reason == Some(technical.trim()) { shown } else { shown.details(technical) }
}

pub type Tip<'a> = &'a dyn Fn(Response, &str) -> Response;
pub type MarkPainter<'a> = &'a dyn Fn(&Painter, Rect, Color32);
pub type BusyPainter<'a> = &'a dyn Fn(&Ui, Rect);

pub(crate) fn plain_tip(response: Response, text: &str) -> Response {
    response.on_hover_text(text)
}

pub struct Hooks<'a> {
    pub tip: Tip<'a>,
    pub reduced: bool,
    pub alert: Option<MarkPainter<'a>>,
    pub busy: Option<BusyPainter<'a>>,
    pub face: Face,
    pub wrap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Failures,
    Warnings,
}

impl Hooks<'static> {
    pub fn plain() -> Self {
        Self { tip: &plain_tip, reduced: false, alert: None, busy: None, face: Face::Failures, wrap: true }
    }
}

#[derive(Clone, Copy)]
pub struct Theme<'a> {
    pub chrome: &'a ChromeStyle,
    pub frame: &'a FrameStyle,
    pub tokens: &'a Tokens,
}

impl<'a> Theme<'a> {
    pub fn of(styles: &'a FamilyStyles, tokens: &'a Tokens) -> Self {
        Self { chrome: &styles.chrome, frame: &styles.frame, tokens }
    }
}

struct Look<'a> {
    c: &'a ChromeStyle,
    frame: &'a FrameStyle,
    tokens: &'a Tokens,
}

impl Look<'_> {
    fn ink(&self, role: scene_style::ColourRole) -> Color32 {
        colour(self.tokens, role)
    }

    fn text(&self, ui: &Ui, text: &str, role: TypeRole, ink: Color32) -> RichText {
        let spec = self.tokens.type_scale.get(role);
        let rich = styled_text(self.tokens, text, &spec, ink);
        let family = crate::text::font_of(self.tokens, &spec).family;
        if ui.ctx().fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
            rich
        } else {
            rich.family(if spec.tabular { FontFamily::Monospace } else { FontFamily::Proportional })
        }
    }

    fn button_width(&self, ui: &Ui, label: &str, size: Size) -> f32 {
        let pad = match size {
            Size::Regular => self.c.button_pad_x,
            Size::Small => self.c.button_small_pad_x,
        };
        let galley = egui::WidgetText::from(self.text(ui, label, self.c.button_font, Color32::PLACEHOLDER)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default);
        (pad + pad + galley.size().x).ceil()
    }
}

fn open_key(id: Id) -> Id {
    id.with("status details open")
}

fn details_label(open: bool) -> &'static str {
    if open { HIDE_DETAILS } else { DETAILS }
}

fn mark(ui: &mut Ui, look: &Look<'_>, tone: Tone, side: f32, hooks: &Hooks<'_>) {
    let c = look.c;
    if tone == Tone::Quiet {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter();
    match tone {
        Tone::Quiet => {}
        Tone::Busy => match hooks.busy {
            Some(paint) => paint(ui, rect),
            None => spinner(ui, look, rect, hooks.reduced),
        },
        Tone::Warning | Tone::Error => {
            let (band, ink) = if tone == Tone::Error { (c.error_band, c.negative_ink) } else { (c.notice_band, c.warning_mark) };
            painter.circle_filled(rect.center(), f32::midpoint(side, 0.0), look.ink(band).gamma_multiply(c.notice_opacity));
            let inner = if side < c.empty_icon_tile_size { side } else { side * c.empty_icon_size / c.empty_icon_tile_size.max(1.0) };
            let glyph = Rect::from_center_size(rect.center(), Vec2::splat(inner));
            match hooks.alert {
                Some(paint) => paint(painter, glyph, look.ink(ink)),
                None => alert_glyph(painter, glyph, look.ink(ink)),
            }
        }
    }
}

fn alert_glyph(painter: &Painter, rect: Rect, ink: Color32) {
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(rect.height()), ink);
}

fn spinner(ui: &Ui, look: &Look<'_>, rect: Rect, reduced: bool) {
    let c = look.c;
    let stroke = c.bar_ring_stroke;
    let r = (f32::midpoint(rect.width().min(rect.height()), 0.0) - stroke * 0.5).max(0.0);
    let painter = ui.painter();
    painter.circle_stroke(rect.center(), r, Stroke::new(stroke, look.ink(c.shell_track)));
    let period = (look.frame.spinner_turn_ms as f32 / 1000.0).max(f32::EPSILON);
    let turn = if reduced { 0.0 } else { (ui.input(|input| input.time) as f32 / period).fract() * std::f32::consts::TAU };
    let start = turn - std::f32::consts::FRAC_PI_2;
    let steps = c.icon_arc_steps_count.max(2) as usize;
    let points: Vec<egui::Pos2> = (0..=steps).map(|step| start + std::f32::consts::FRAC_PI_2 * step as f32 / steps as f32).map(|a| rect.center() + Vec2::new(a.cos(), a.sin()) * r).collect();
    painter.add(egui::Shape::line(points, Stroke::new(stroke, look.ink(c.shell_accent_tint))));
    if !reduced {
        ui.ctx().request_repaint();
    }
}

fn label(ui: &mut Ui, text: RichText, sense: Sense, wrap: bool) -> Response {
    let label = egui::Label::new(text).sense(sense);
    ui.add(if wrap { label.wrap() } else { label.extend() })
}

pub fn reason_on_face<'a>(status: &Status<'a>) -> Option<&'a str> {
    reason_shown(status, Face::Failures)
}

fn reason_shown<'a>(status: &Status<'a>, face: Face) -> Option<&'a str> {
    status.reason.filter(|_| status.tone == Tone::Error || (face == Face::Warnings && status.tone == Tone::Warning))
}

fn reason_line(ui: &mut Ui, look: &Look<'_>, status: &Status<'_>, face: Face) {
    if let Some(reason) = reason_shown(status, face) {
        let text = look.text(ui, reason, TypeRole::Label, look.ink(look.c.quiet_ink));
        let line = label(ui, text, Sense::hover(), true);
        line.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, reason));
        ui.ctx().accesskit_node_builder(line.id, |node| {
            node.set_role(egui::accesskit::Role::Label);
            node.set_label(reason);
        });
    }
}

fn title(ui: &mut Ui, look: &Look<'_>, status: &Status<'_>, role: TypeRole, wrap: bool, hooks: &Hooks<'_>) {
    let ink = look.ink(look.c.overlay_ink);
    let sense = if status.reason.is_some() { Sense::hover() | Sense::focusable_noninteractive() } else { Sense::hover() };
    let text = look.text(ui, status.title, role, ink);
    let response = label(ui, text, sense, wrap);
    let spoken = status.spoken();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, spoken.as_str()));
    let role = match status.tone {
        Tone::Error => egui::accesskit::Role::Alert,
        Tone::Busy => egui::accesskit::Role::ProgressIndicator,
        Tone::Quiet | Tone::Warning => egui::accesskit::Role::Status,
    };
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(role);
        node.set_label(spoken.as_str());
        if let Some(reason) = status.reason {
            node.set_description(reason);
        }
    });
    if let Some(reason) = status.reason.filter(|_| reason_shown(status, hooks.face).is_none()) {
        let _ = (hooks.tip)(response, reason);
    }
}

fn pressed(response: &Response, press: Press, into: &mut Option<Press>) {
    if response.clicked() {
        *into = Some(press);
    }
}

fn controls(ui: &mut Ui, look: &Look<'_>, id: Id, status: &Status<'_>, size: Size, out: &mut Option<Press>) {
    let open = ui.ctx().data(|data| data.get_temp::<bool>(open_key(id))).unwrap_or(false);
    if let Some(action) = status.action {
        let kind = if size == Size::Regular { Kind::Primary } else { Kind::Secondary };
        pressed(&button(ui, look.c, look.tokens, kind, size, action), Press::Action, out);
    }
    if status.details.is_some() && button(ui, look.c, look.tokens, Kind::Quiet, size, details_label(open)).clicked() {
        ui.ctx().data_mut(|data| data.insert_temp(open_key(id), !open));
    }
}

fn disclosed(ui: &mut Ui, look: &Look<'_>, id: Id, status: &Status<'_>, hooks: &Hooks<'_>, out: &mut Option<Press>) {
    let Some(details) = status.details else { return };
    if !ui.ctx().data(|data| data.get_temp::<bool>(open_key(id))).unwrap_or(false) {
        return;
    }
    let c = look.c;
    let (pad_x, pad_y) = (look.tokens.space.get(SpaceRole::Md), look.tokens.space.get(SpaceRole::Sm));
    let copy = crate::metrics::icon_button(c, crate::metrics::Density::Menu);
    let margin = |pad: f32| pad.round().clamp(0.0, f32::from(i8::MAX)) as i8;
    ui.add_space(c.popover_gap);
    let line = look.tokens.type_scale.get(TypeRole::Label).line_height;
    let room = ui.available_height() - pad_y - pad_y - c.control_stroke - c.control_stroke;
    let view = c.settings_report_max_height.min(room).max(line);
    let well = egui::Frame::new()
        .fill(look.ink(c.button_band))
        .stroke(Stroke::new(c.control_stroke, look.ink(c.divider_line)))
        .corner_radius(radius(look.tokens, RadiusRole::Control))
        .inner_margin(egui::Margin { left: margin(pad_x), right: margin(pad_y), top: margin(pad_y), bottom: margin(pad_y) });
    well.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(pad_y, 0.0);
        ui.horizontal_top(|ui| {
            let text_width = (ui.available_width() - copy.hit - pad_y - pad_y - c.control_stroke).max(0.0);
            let shown = ui.allocate_ui_with_layout(Vec2::new(text_width, view), Flow::top_down(Align::Min), |ui| {
                ui.set_width(text_width);
                let scroll = if hooks.wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
                scroll.id_salt(id.with("status details")).max_height(view).min_scrolled_height(line).show(ui, |ui| {
                    let text = look.text(ui, details, TypeRole::Label, look.ink(c.overlay_ink)).family(FontFamily::Monospace);
                    let label = egui::Label::new(text).selectable(true);
                    ui.add(if hooks.wrap { label.wrap() } else { label.extend() });
                });
            });
            let tall = shown.response.rect.height().max(copy.hit);
            let (rule, _) = ui.allocate_exact_size(Vec2::new(c.control_stroke, tall), Sense::hover());
            ui.painter().rect_filled(rule, 0.0, look.ink(c.divider_line));
            let pressed_copy = crate::button::icon_button(ui, c, look.tokens, copy, crate::glyph::Icon::Copy, COPY_DETAILS, crate::state::Availability::Open);
            pressed(&(hooks.tip)(pressed_copy, COPY_DETAILS), Press::Copy, out);
        });
    });
}

fn column(ui: &mut Ui, look: &Look<'_>, id: Id, status: &Status<'_>, hooks: &Hooks<'_>, out: &mut Option<Press>) -> f32 {
    let c = look.c;
    let width = c.empty_detail_max_width.min(ui.available_width());
    let inner = ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(c.button_gap, 0.0);
        mark(ui, look, status.tone, c.empty_icon_tile_size, hooks);
        if status.tone != Tone::Quiet {
            ui.add_space(c.settings_row_pad_y);
        }
        ui.scope(|ui| {
            ui.set_max_width(width);
            title(ui, look, status, c.empty_title_font, true, hooks);
            if reason_shown(status, hooks.face).is_some() {
                ui.add_space(c.popover_gap);
                reason_line(ui, look, status, hooks.face);
            }
        });
        if let Some(quantity) = status.quantity {
            ui.add_space(c.popover_gap);
            ui.label(look.text(ui, quantity, TypeRole::Label, look.ink(c.quiet_ink)));
        }
        let open = ui.ctx().data(|data| data.get_temp::<bool>(open_key(id))).unwrap_or(false);
        let labels: Vec<&str> = status.action.into_iter().chain(status.details.map(|_| details_label(open))).collect();
        if !labels.is_empty() {
            ui.add_space(c.settings_row_pad_x);
            let row = labels.iter().map(|label| look.button_width(ui, label, Size::Regular)).sum::<f32>() + c.button_gap * labels.len().saturating_sub(1) as f32;
            ui.allocate_ui_with_layout(Vec2::new(row, c.button_height), Flow::left_to_right(Align::Center), |ui| controls(ui, look, id, status, Size::Regular, out));
        }
        ui.scope(|ui| {
            ui.set_max_width(width);
            disclosed(ui, look, id, status, hooks, out);
        });
    });
    inner.response.rect.height()
}

fn card(ui: &mut Ui, look: &Look<'_>, id: Id, status: &Status<'_>, hooks: &Hooks<'_>) -> Option<Press> {
    let mut out = None;
    ui.push_id(id, |ui| column(ui, look, id, status, hooks, &mut out));
    out
}

fn plate(ui: &mut Ui, look: &Look<'_>, id: Id, status: &Status<'_>, hooks: &Hooks<'_>) -> Option<Press> {
    let area = ui.max_rect();
    let held_key = id.with("status height");
    let held = ui.ctx().data(|data| data.get_temp::<f32>(held_key)).unwrap_or(0.0);
    let top = f32::midpoint((area.height() - held).max(0.0), 0.0);
    let mut out = None;
    let mut used = 0.0;
    ui.scope_builder(UiBuilder::new().max_rect(area).id_salt(id), |ui| {
        ui.add_space(top);
        used = column(ui, look, id, status, hooks, &mut out);
    });
    if (held - used).abs() > 1.0 && used > 0.0 {
        ui.ctx().data_mut(|data| data.insert_temp(held_key, used));
        ui.ctx().request_repaint();
    }
    out
}

fn inline(ui: &mut Ui, look: &Look<'_>, id: Id, status: &Status<'_>, hooks: &Hooks<'_>) -> Option<Press> {
    let c = look.c;
    let mut out = None;
    ui.push_id(id, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(c.button_gap, c.menu_item_gap);
            ui.horizontal(|ui| {
                mark(ui, look, status.tone, c.menu_icon_size, hooks);
                title(ui, look, status, TypeRole::BodyStrong, true, hooks);
                if let Some(quantity) = status.quantity {
                    ui.label(look.text(ui, quantity, TypeRole::Label, look.ink(c.quiet_ink)));
                }
            });
            reason_line(ui, look, status, hooks.face);
            if status.action.is_some() || status.details.is_some() {
                ui.add_space(c.popover_gap);
                ui.horizontal(|ui| controls(ui, look, id, status, Size::Small, &mut out));
            }
            disclosed(ui, look, id, status, hooks, &mut out);
        });
    });
    out
}

pub fn busy(ui: &mut Ui, theme: Theme<'_>, side: f32, hooks: &Hooks<'_>) {
    mark(ui, &Look { c: theme.chrome, frame: theme.frame, tokens: theme.tokens }, Tone::Busy, side, hooks);
}

pub fn status(ui: &mut Ui, theme: Theme<'_>, id: Id, status: &Status<'_>, layout: Layout, hooks: &Hooks<'_>) -> Option<Press> {
    let look = Look { c: theme.chrome, frame: theme.frame, tokens: theme.tokens };
    match layout {
        Layout::Plate => plate(ui, &look, id, status, hooks),
        Layout::Card => card(ui, &look, id, status, hooks),
        Layout::Inline => inline(ui, &look, id, status, hooks),
    }
}
