use app_state::{
    document::Stored,
    settings::{Motion, Scheme, Settings},
};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Stroke, TextStyle, Ui, Vec2};
use scene_style::{ChromeStyle, ColourRole, Mode, RadiusRole, Scale, SpaceRole, Theme, Tokens, TypeRole};
use std::sync::Arc;

pub fn colour(tokens: &Tokens, role: ColourRole) -> Color32 {
    let c = tokens.colour(role);
    Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

fn whole(value: f32, most: f32) -> f32 {
    value.round().clamp(0.0, most)
}

fn margin(x: f32, y: f32) -> Margin {
    Margin::symmetric(whole(x, f32::from(i8::MAX)) as i8, whole(y, f32::from(i8::MAX)) as i8)
}

pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = Vec::new();
    for face in scene_text::bundled_fonts() {
        fonts.font_data.insert(face.name.to_owned(), Arc::new(egui::FontData::from_static(face.bytes)));
        names.push(face.name.to_owned());
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(family).or_default();
        for name in names.iter().rev() {
            list.insert(0, name.clone());
        }
    }
    fonts
}

pub fn read_settings() -> Settings {
    let path = platform::process().config().map(|config| config.join("settings.json"));
    let read = path.as_ref().map_err(ToString::to_string).and_then(|path| std::fs::read(path).map_err(|error| error.to_string()));
    match read.and_then(|bytes| serde_json::from_slice::<Stored<Settings>>(&bytes).map_err(|error| error.to_string())) {
        Ok(Stored(settings)) => settings,
        Err(_) => Settings::default(),
    }
}

pub fn mode(settings: &Settings, system_dark: bool) -> Mode {
    match settings.appearance.scheme {
        Scheme::Light => Mode::Light,
        Scheme::Dark => Mode::Dark,
        Scheme::System if system_dark => Mode::Dark,
        Scheme::System => Mode::Light,
    }
}

pub fn theme(settings: &Settings, mode: Mode) -> Theme {
    app_state::look::resolve(settings, mode).unwrap_or_else(|_| app_state::look::fallback(mode, settings.appearance.chart_motion))
}

pub fn reduced(settings: &Settings) -> bool {
    settings.appearance.motion == Motion::Reduced
}

#[derive(Clone, Debug)]
pub struct Kit {
    pub c: ChromeStyle,
    pub tokens: Tokens,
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
pub enum Severity {
    Warning,
    Error,
}

impl Kit {
    pub fn new(theme: &Theme, reduced: bool) -> Self {
        let unit = Scale::new(1.0).expect("one is a usable scale");
        let tokens = Tokens::resolve(theme, unit);
        Self { c: tokens.styles().chrome.floating(), tokens, reduced }
    }

    pub fn ink(&self, role: ColourRole) -> Color32 {
        colour(&self.tokens, role)
    }

    pub fn faded(&self, role: ColourRole, opacity: f32) -> Color32 {
        self.ink(role).gamma_multiply(opacity)
    }

    pub fn radius(&self, role: RadiusRole) -> CornerRadius {
        CornerRadius::same(whole(self.tokens.radius.get(role), f32::from(u8::MAX)) as u8)
    }

    pub fn font(&self, role: TypeRole) -> FontId {
        FontId::new(self.tokens.type_scale.get(role).size, FontFamily::Proportional)
    }

    pub fn text(&self, text: impl Into<String>, font: TypeRole, ink: ColourRole) -> RichText {
        RichText::new(text).font(self.font(font)).color(self.ink(ink))
    }

    pub fn strong(&self, text: impl Into<String>, font: TypeRole, ink: ColourRole) -> RichText {
        RichText::new(text).font(self.font(font)).color(self.ink(ink)).variation(b"wght", 600.0)
    }

    pub fn space(&self, role: SpaceRole) -> f32 {
        self.tokens.space.get(role)
    }

    pub fn style(&self) -> egui::Style {
        let c = &self.c;
        let tokens = &self.tokens;
        let ink = |role| colour(tokens, role);
        let line = c.control_stroke;
        let mut style = egui::Style::default();
        let mut visuals = if tokens.mode == Mode::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.override_text_color = Some(ink(ColourRole::TextPrimary));
        visuals.weak_text_color = Some(ink(c.quiet_ink));
        visuals.hyperlink_color = ink(ColourRole::AccentInk);
        visuals.warn_fg_color = ink(ColourRole::TextWarning);
        visuals.error_fg_color = ink(ColourRole::TextNegative);
        let plate = ink(c.overlay_plate);
        let grounded = tokens.colour(c.overlay_plate).over(tokens.colour(c.overlay_ground));
        visuals.panel_fill = plate;
        visuals.window_fill = Color32::from_rgba_unmultiplied(grounded.srgb.r, grounded.srgb.g, grounded.srgb.b, scene_style::pack_alpha(grounded.alpha));
        visuals.window_stroke = Stroke::new(line, ink(c.overlay_edge));
        visuals.window_corner_radius = self.radius(c.overlay_radius);
        visuals.menu_corner_radius = self.radius(c.overlay_radius);
        visuals.extreme_bg_color = ink(c.button_band);
        visuals.faint_bg_color = ink(c.row_hover_band);
        visuals.selection.bg_fill = ink(c.row_selected_band);
        visuals.selection.stroke = Stroke::new(c.focus_stroke, ink(c.focus_line));
        visuals.disabled_alpha = c.disabled_opacity;
        let control = self.radius(c.chip_radius);
        for (state, fill) in [
            (&mut visuals.widgets.noninteractive, plate),
            (&mut visuals.widgets.inactive, ink(c.button_band)),
            (&mut visuals.widgets.hovered, ink(c.button_hover_band)),
            (&mut visuals.widgets.active, ink(c.button_press_band)),
            (&mut visuals.widgets.open, ink(c.button_press_band)),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(line, ink(c.control_line));
            state.fg_stroke = Stroke::new(line, ink(c.button_ink));
            state.corner_radius = control;
            state.expansion = 0.0;
        }
        visuals.widgets.active.bg_stroke = Stroke::new(c.focus_stroke, ink(c.focus_line));
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(line, ink(c.divider_line));
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(line, ink(c.quiet_ink));
        style.visuals = visuals;
        style.text_styles = [
            (TextStyle::Small, self.font(c.group_font)),
            (TextStyle::Body, self.font(TypeRole::Body)),
            (TextStyle::Button, self.font(c.button_font)),
            (TextStyle::Heading, self.font(c.heading_font)),
            (TextStyle::Monospace, FontId::new(tokens.type_scale.get(TypeRole::Data).size, FontFamily::Monospace)),
        ]
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = egui::vec2(c.button_gap, tokens.space.get(SpaceRole::Sm));
        spacing.button_padding = egui::vec2(c.button_pad_x, tokens.space.get(SpaceRole::Xs));
        spacing.window_margin = margin(tokens.space.get(SpaceRole::Lg), tokens.space.get(SpaceRole::Lg));
        spacing.interact_size = egui::vec2(c.button_height, c.button_small_height);
        let bar = egui::style::ScrollStyle { bar_width: c.scroll_bar_width, ..egui::style::ScrollStyle::floating() };
        spacing.scroll = bar;
        style.animation_time = if self.reduced { 0.0 } else { tokens.motion.hover.seconds() };
        if self.reduced {
            style.scroll_animation = egui::style::ScrollAnimation::none();
        }
        style
    }

    pub fn panel(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.ink(self.c.overlay_plate))
            .stroke(Stroke::new(self.c.control_stroke, self.ink(self.c.overlay_edge)))
            .inner_margin(margin(self.space(SpaceRole::Lg), self.space(SpaceRole::Md)))
    }

    pub fn rim(&self, painter: &egui::Painter, rect: egui::Rect) {
        let c = &self.c;
        let edge = Stroke::new(c.control_stroke, self.ink(c.overlay_highlight));
        if edge.color.a() > 0 {
            painter.hline(rect.x_range(), rect.top() + f32::midpoint(c.control_stroke, 0.0), edge);
        }
    }

    pub fn track(&self) -> egui::Frame {
        egui::Frame::new().fill(self.ink(self.c.tab_track_band)).corner_radius(self.radius(self.c.chip_radius)).inner_margin(margin(self.c.tab_track_pad, self.c.tab_track_pad))
    }
}

pub fn button(ui: &mut Ui, kit: &Kit, kind: Kind, label: &str, enabled: bool) -> Response {
    let c = &kit.c;
    let (band, ink) = match kind {
        Kind::Primary => (kit.ink(c.primary_band), kit.ink(c.primary_ink)),
        Kind::Secondary => (kit.ink(c.button_band), kit.ink(c.button_ink)),
        Kind::Quiet => (Color32::TRANSPARENT, kit.ink(c.quiet_ink)),
        Kind::Danger => (kit.faded(c.danger_band, c.danger_opacity), kit.ink(c.danger_ink)),
    };
    let line = if kind == Kind::Secondary { Stroke::new(c.control_stroke, kit.ink(c.control_line)) } else { Stroke::NONE };
    let height = c.button_small_height;
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = Vec2::new(c.button_small_pad_x, 0.0);
        ui.add_enabled(enabled, egui::Button::new(RichText::new(label).font(kit.font(c.button_font)).color(ink)).fill(band).stroke(line).corner_radius(kit.radius(c.chip_radius)).min_size(Vec2::new(height, height)))
    })
    .inner
}

pub fn icon_button(ui: &mut Ui, kit: &Kit, icon: widget_core::icons::Icon, name: &str) -> Response {
    use widget_core::icons::Part;
    let c = &kit.c;
    let side = c.button_small_height;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, kit.radius(c.chip_radius), kit.ink(c.button_press_band));
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, kit.radius(c.chip_radius), kit.ink(c.button_hover_band));
    }
    let glyph = egui::Rect::from_center_size(rect.center(), Vec2::splat(side * 0.6));
    let scale = glyph.width() / widget_core::icons::grid();
    let stroke = Stroke::new((widget_core::icons::stroke_width() * scale).max(1.0), kit.ink(c.quiet_ink));
    let at = |(x, y): (f32, f32)| egui::pos2(glyph.left() + x * scale, glyph.top() + y * scale);
    for part in icon.parts() {
        let shape = match part {
            Part::Polyline(points) => egui::Shape::line(points.iter().copied().map(at).collect(), stroke),
            Part::Polygon(points) => egui::Shape::closed_line(points.iter().copied().map(at).collect(), stroke),
            Part::Rect { x, y, w, h, .. } => egui::Shape::rect_stroke(egui::Rect::from_min_max(at((*x, *y)), at((x + w, y + h))), CornerRadius::ZERO, stroke, egui::StrokeKind::Middle),
            Part::FilledRect { x, y, w, h, .. } => egui::Shape::rect_filled(egui::Rect::from_min_max(at((*x, *y)), at((x + w, y + h))), CornerRadius::ZERO, stroke.color),
            Part::Circle { cx, cy, r } => egui::Shape::circle_stroke(at((*cx, *cy)), r * scale, stroke),
            Part::Dot { cx, cy, r } => egui::Shape::circle_filled(at((*cx, *cy)), r * scale, stroke.color),
            Part::Arc { .. } | Part::FilledPoly(_) => continue,
        };
        painter.add(shape);
    }
    response.on_hover_text(name)
}

pub fn group(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.group_font, kit.c.group_ink))
}

pub fn heading(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.heading_font, kit.c.overlay_ink))
}

pub fn quiet(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.add(egui::Label::new(kit.text(text, TypeRole::Label, kit.c.quiet_ink)).wrap())
}

pub fn body(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.add(egui::Label::new(kit.text(text, TypeRole::Body, kit.c.overlay_ink)).wrap())
}

pub fn notice(ui: &mut Ui, kit: &Kit, tone: Severity, add: impl FnOnce(&mut Ui)) {
    let c = &kit.c;
    let band = match tone {
        Severity::Warning => kit.faded(c.notice_band, c.notice_opacity),
        Severity::Error => kit.faded(c.error_band, c.notice_opacity),
    };
    egui::Frame::new().fill(band).corner_radius(kit.radius(c.control_radius)).inner_margin(margin(c.notice_pad_x, c.notice_pad_y)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = c.notice_gap;
        ui.vertical(add);
    });
}

pub fn notice_ink(kit: &Kit, tone: Severity) -> ColourRole {
    match tone {
        Severity::Warning => kit.c.notice_ink,
        Severity::Error => kit.c.error_ink,
    }
}

pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, kit: &Kit, name: &str, current: T, options: &[(T, &str)], enabled: bool) -> Option<T> {
    let c = &kit.c;
    let mut chosen = None;
    kit.track().show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = c.tab_gap;
        ui.horizontal(|ui| {
            for (value, label) in options {
                let selected = current == *value;
                let ink = if selected { c.tab_selected_ink } else { c.tab_ink };
                let fill = if selected { kit.ink(c.tab_selected_band) } else { Color32::TRANSPARENT };
                let response = ui
                    .scope(|ui| {
                        ui.spacing_mut().button_padding = Vec2::new(c.tab_pad_x, 0.0);
                        ui.add_enabled(
                            enabled,
                            egui::Button::new(RichText::new(*label).font(kit.font(c.tab_font)).color(kit.ink(ink))).selected(selected).fill(fill).frame_when_inactive(selected).corner_radius(kit.radius(c.chip_radius)).min_size(Vec2::new(c.tab_height, c.tab_height)),
                        )
                    })
                    .inner;
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, selected, format!("{name}: {label}")));
                if response.clicked() && !selected {
                    chosen = Some(*value);
                }
            }
        });
    });
    chosen
}

pub fn divider(ui: &mut Ui, kit: &Kit) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, kit.c.control_stroke), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, kit.ink(kit.c.divider_line));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_follows_the_replay_apps_scheme_and_its_chosen_theme() {
        let mut settings = Settings::default();
        settings.appearance.scheme = Scheme::System;
        assert_eq!(mode(&settings, true), Mode::Dark);
        assert_eq!(mode(&settings, false), Mode::Light);
        settings.appearance.scheme = Scheme::Light;
        assert_eq!(mode(&settings, true), Mode::Light);
        let reference = theme(&Settings::default(), Mode::Dark);
        assert_eq!(Kit::new(&reference, false).tokens.mode, Mode::Dark);
        let mut custom = Settings::default();
        let mut mine = app_state::look::built_in_theme(app_state::look::built_in("lagoon").unwrap());
        mine.id = "mine".into();
        mine.name = "Mine".into();
        custom.themes.push(mine.clone());
        custom.appearance.theme = "mine".into();
        assert_eq!(theme(&custom, Mode::Dark), app_state::look::derive(&mine, Mode::Dark, custom.appearance.chart_motion).unwrap(), "the tray app draws the chosen theme");
        mine.dark.canvas = "nonsense".into();
        custom.themes = vec![mine];
        assert_eq!(theme(&custom, Mode::Dark), theme(&Settings::default(), Mode::Dark), "a theme with an unreadable colour falls back to the built-in one");
    }
}
