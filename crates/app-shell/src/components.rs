use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, RadiusRole, Tokens, TypeRole};
use widget_core::{TipValue, Tone, Tooltip};

#[derive(Clone, Debug)]
pub struct Kit {
    pub c: ChromeStyle,
    pub tokens: Tokens,
    pub bar: f32,
    pub reduced: bool,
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

pub fn colour(tokens: &Tokens, role: ColourRole) -> Color32 {
    let c = tokens.colour(role);
    Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

impl Kit {
    pub fn new(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Self {
        Self { c: styles.chrome, tokens: tokens.clone(), bar: styles.frame.header_height, reduced }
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
        FontId::new(self.tokens.type_scale.get(role).size, FontFamily::Proportional)
    }

    pub fn text(&self, text: impl Into<String>, font: TypeRole, ink: ColourRole) -> RichText {
        RichText::new(text).font(self.font(font)).color(self.ink(ink))
    }

    pub fn space(&self, role: scene_style::SpaceRole) -> f32 {
        self.tokens.space.get(role)
    }

    fn margin(x: f32, y: f32) -> Margin {
        let at = |v: f32| v.round().clamp(0.0, f32::from(i8::MAX)) as i8;
        Margin::symmetric(at(x), at(y))
    }

    pub fn overlay(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.ink(self.c.overlay_plate))
            .stroke(Stroke::new(self.c.control_stroke, self.ink(self.c.overlay_line)))
            .corner_radius(self.radius(self.c.overlay_radius))
            .inner_margin(Self::margin(self.space(scene_style::SpaceRole::Lg), self.space(scene_style::SpaceRole::Lg)))
    }

    pub fn ground(&self) -> egui::Frame {
        egui::Frame::new().fill(self.ink(self.c.overlay_ground)).corner_radius(self.radius(self.c.overlay_radius))
    }

    pub fn track(&self) -> egui::Frame {
        egui::Frame::new().fill(self.ink(self.c.tab_track_band)).corner_radius(self.radius(self.c.chip_radius)).inner_margin(Self::margin(self.c.tab_track_pad, self.c.tab_track_pad))
    }
}

pub fn overlay<R>(ui: &mut Ui, kit: &Kit, frame: egui::Frame, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ground = kit.ground().corner_radius(frame.corner_radius);
    ground.show(ui, |ui| frame.show(ui, add).inner).inner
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
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(pad, 0.0);
        ui.add(egui::Button::new(RichText::new(label).font(kit.font(c.button_font)).color(ink)).fill(band).stroke(line).corner_radius(kit.radius(c.chip_radius)).min_size(Vec2::new(height, height)))
    })
    .inner
}

pub fn field(ui: &mut Ui, kit: &Kit, text: &mut String, name: &str, id: egui::Id) -> Response {
    let c = &kit.c;
    let response = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(name)
            .font(kit.font(c.field_font))
            .margin(Kit::margin(c.field_pad_x, 0.0))
            .vertical_align(egui::Align::Center)
            .min_size(Vec2::new(0.0, c.field_height))
            .desired_width(f32::INFINITY),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
    response
}

pub fn row(ui: &mut Ui, kit: &Kit, selected: bool, label: &str) -> Response {
    let c = &kit.c;
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(c.row_pad_x, 0.0);
        let width = ui.available_width();
        ui.add(egui::Button::selectable(selected, RichText::new(label).font(kit.font(c.button_font)).color(kit.ink(c.row_ink))).min_size(Vec2::new(width, c.row_height)).corner_radius(kit.radius(c.control_radius)))
    })
    .inner
}

pub fn tab(ui: &mut Ui, kit: &Kit, selected: bool, label: &str) -> Response {
    let c = &kit.c;
    let ink = if selected { c.tab_selected_ink } else { c.tab_ink };
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(c.tab_pad_x, 0.0);
        let fill = if selected { kit.ink(c.tab_selected_band) } else { Color32::TRANSPARENT };
        ui.add(egui::Button::new(RichText::new(label).font(kit.font(c.tab_font)).color(kit.ink(ink))).selected(selected).fill(fill).frame_when_inactive(selected).corner_radius(kit.radius(c.chip_radius)).min_size(Vec2::new(c.tab_height, c.tab_height)))
    })
    .inner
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

pub fn modal<R>(ctx: &egui::Context, kit: &Kit, id: &str, add: impl FnOnce(&mut Ui) -> R) -> egui::ModalResponse<R> {
    let c = &kit.c;
    let frame = kit.overlay().inner_margin(Kit::margin(c.modal_pad_x, c.modal_pad_y));
    egui::Modal::new(egui::Id::new(id)).frame(egui::Frame::NONE).backdrop_color(kit.faded(c.scrim_band, c.scrim_opacity)).show(ctx, |ui| {
        overlay(ui, kit, frame, |ui| {
            ui.set_max_width(c.modal_width);
            add(ui)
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
        ui.spacing_mut().item_spacing.x = c.notice_gap;
        ui.vertical(|ui| {
            ui.add(egui::Label::new(kit.text(text, TypeRole::Body, ink)).wrap());
            if let Some(action) = action {
                pressed = button(ui, kit, Kind::Secondary, Size::Small, action).clicked();
            }
        });
    });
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
        painter.rect_stroke(rect, kit.radius(shape), Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), egui::StrokeKind::Outside);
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
    response.on_hover_text(name)
}

fn tip_value(kit: &Kit, value: &TipValue, tone: Tone) -> (String, Color32, Option<String>) {
    let c = &kit.c;
    let toned = match tone {
        Tone::Default => kit.ink(c.overlay_ink),
        Tone::Positive => kit.ink(c.positive_ink),
        Tone::Negative => kit.ink(c.negative_ink),
        Tone::Muted => kit.ink(c.overlay_quiet_ink),
    };
    let quiet = kit.ink(c.overlay_quiet_ink);
    let why = |reason: &str| (!reason.is_empty()).then(|| reason.to_owned());
    match value {
        TipValue::Exact(text) | TipValue::Text(text) => (text.clone(), toned, None),
        TipValue::Partial { exact, reason } => (format!("{exact} ({})", widget_core::format::PARTIAL_LABEL), toned, why(reason)),
        TipValue::AtLeast { exact, reason } => (format!("≥ {exact}"), toned, why(reason)),
        TipValue::NotRecorded(reason) => (widget_core::format::NOT_RECORDED_LABEL.to_owned(), quiet, why(reason)),
        TipValue::NotApplicable(reason) => (widget_core::format::NOT_APPLICABLE_LABEL.to_owned(), quiet, why(reason)),
        TipValue::Pending(reason) => (widget_core::format::LOADING_LABEL.to_owned(), quiet, why(reason)),
    }
}

pub fn tooltip(ctx: &egui::Context, kit: &Kit, id: egui::Id, tip: &Tooltip, anchor: egui::Rect) {
    let c = &kit.c;
    let at = match ctx.pointer_hover_pos().filter(|p| anchor.contains(*p)) {
        Some(p) => p + Vec2::splat(c.tooltip_offset),
        None => egui::pos2(anchor.right() + c.tooltip_offset, anchor.top()),
    };
    let lift = kit.tokens.glass(scene_style::GlassTier::Flat, scene_style::GlassSurface::Overlay).shadow[0];
    let [r, g, b, a] = [lift.colour.srgb.r, lift.colour.srgb.g, lift.colour.srgb.b, scene_style::pack_alpha(lift.colour.alpha)];
    let whole = |v: f32| v.round().clamp(0.0, f32::from(u8::MAX)) as u8;
    let shadow = egui::Shadow { offset: [lift.x.round() as i8, lift.y.round() as i8], blur: whole(lift.blur), spread: whole(lift.spread), color: Color32::from_rgba_unmultiplied(r, g, b, a) };
    let frame = egui::Frame::new()
        .fill(kit.ink(c.overlay_plate))
        .stroke(Stroke::new(c.control_stroke, kit.ink(c.overlay_line)))
        .corner_radius(kit.radius(c.chip_radius))
        .shadow(shadow)
        .inner_margin(Kit::margin(c.tooltip_pad_x, c.tooltip_pad_y));
    egui::Area::new(id).order(egui::Order::Tooltip).fixed_pos(at).constrain(true).interactable(false).show(ctx, |ui| {
        overlay(ui, kit, frame, |ui| {
            ui.set_max_width(c.tooltip_max_width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing.y = c.tooltip_row_gap;
            ui.spacing_mut().interact_size.y = 0.0;
            let font = kit.font(c.tooltip_font);
            let small = kit.font(TypeRole::Label);
            ui.label(RichText::new(&tip.title).font(kit.font(c.tooltip_title_font)).color(kit.ink(c.overlay_ink)));
            if let Some(hour) = tip.hour {
                ui.label(RichText::new(widget_core::date::format_date_time(hour)).font(small.clone()).color(kit.ink(c.overlay_quiet_ink)));
            }
            ui.add_space(kit.space(scene_style::SpaceRole::Xs));
            egui::Grid::new(id.with("rows")).spacing(Vec2::new(kit.space(scene_style::SpaceRole::Xl), c.tooltip_row_gap)).show(ui, |ui| {
                for row in &tip.rows {
                    if row.divider {
                        ui.separator();
                        ui.separator();
                        ui.end_row();
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                        if row.indent {
                            ui.add_space(c.tooltip_swatch_size + c.tooltip_row_gap);
                        }
                        if let Some(paint) = row.swatch {
                            let [r, g, b, a] = paint.resolve(&kit.tokens).0.to_le_bytes();
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(c.tooltip_swatch_size), Sense::hover());
                            ui.painter().rect_filled(rect, kit.radius(RadiusRole::Mark), Color32::from_rgba_unmultiplied(r, g, b, a));
                        }
                        let label = RichText::new(&row.label).font(font.clone()).color(kit.ink(c.overlay_quiet_ink));
                        ui.label(if row.strong { label.strong() } else { label });
                    });
                    let (text, ink, why) = tip_value(kit, &row.value, row.tone);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        let value = RichText::new(text).font(font.clone()).color(ink);
                        ui.label(if row.strong { value.strong() } else { value });
                        if let Some(hour) = row.hour {
                            ui.label(RichText::new(widget_core::date::format_date_time(hour)).font(small.clone()).color(kit.ink(c.overlay_quiet_ink)));
                        }
                        if let Some(why) = why {
                            ui.label(RichText::new(why).font(small.clone()).color(kit.ink(c.overlay_quiet_ink)));
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(note) = &tip.note {
                ui.label(RichText::new(note).font(font).color(kit.ink(c.overlay_quiet_ink)));
            }
        });
    });
}
