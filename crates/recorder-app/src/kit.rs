use app_state::{
    document::Stored,
    settings::{Motion, Scheme, Settings},
};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Stroke, TextStyle, Ui, Vec2};
use scene_style::{ChromeStyle, ColourRole, FrameStyle, Mode, RadiusRole, Scale, SpaceRole, Theme, Tokens, TypeRole};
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
    pub frame: FrameStyle,
    pub tokens: Tokens,
    pub reduced: bool,
}

pub use chrome_controls::Kind;

impl Kit {
    pub fn new(theme: &Theme, reduced: bool) -> Self {
        let unit = Scale::new(1.0).expect("one is a usable scale");
        let tokens = Tokens::resolve(theme, unit);
        let styles = tokens.styles();
        Self { c: styles.chrome.floating(), frame: styles.frame, tokens, reduced }
    }

    pub fn status_theme(&self) -> chrome_controls::status::Theme<'_> {
        chrome_controls::status::Theme { chrome: &self.c, frame: &self.frame, tokens: &self.tokens }
    }

    pub fn ink(&self, role: ColourRole) -> Color32 {
        colour(&self.tokens, role)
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
            .inner_margin(Margin::ZERO)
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
    ui.add_enabled_ui(enabled, |ui| chrome_controls::button(ui, &kit.c, &kit.tokens, kind, chrome_controls::Size::Small, label)).inner
}

pub fn group(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.group_font, kit.c.group_ink))
}

pub fn heading(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.label(kit.text(text, kit.c.heading_font, kit.c.overlay_ink))
}

pub fn body(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    ui.add(egui::Label::new(kit.text(text, TypeRole::Body, kit.c.overlay_ink)).wrap())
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
    ui.painter().rect_filled(rect, CornerRadius::ZERO, kit.ink(ColourRole::Hairline));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Minimise,
    Close,
    Back,
    Settings,
    Recordings,
    Folder,
    More,
    App,
}

fn paint_glyph(painter: &egui::Painter, glyph: Glyph, centre: egui::Pos2, size: f32, ink: Color32) {
    let stroke = Stroke::new(1.0, ink);
    let half = size / 2.0;
    let at = |x: f32, y: f32| egui::pos2(centre.x + x * half, centre.y + y * half);
    match glyph {
        Glyph::Minimise => {
            painter.line_segment([at(-1.0, 0.0), at(1.0, 0.0)], stroke);
        }
        Glyph::Close => {
            painter.line_segment([at(-1.0, -1.0), at(1.0, 1.0)], stroke);
            painter.line_segment([at(1.0, -1.0), at(-1.0, 1.0)], stroke);
        }
        Glyph::Back => {
            painter.line_segment([at(0.35, -0.8), at(-0.35, 0.0)], Stroke::new(1.5, ink));
            painter.line_segment([at(-0.35, 0.0), at(0.35, 0.8)], Stroke::new(1.5, ink));
        }
        Glyph::Settings => {
            painter.circle_stroke(centre, half * 0.55, Stroke::new(1.5, ink));
            for tooth in 0..8 {
                let angle = std::f32::consts::TAU * tooth as f32 / 8.0;
                let (sin, cos) = angle.sin_cos();
                painter.line_segment([at(cos * 0.62, sin * 0.62), at(cos, sin)], Stroke::new(1.6, ink));
            }
            painter.circle_stroke(centre, half * 0.2, stroke);
        }
        Glyph::Recordings => {
            for row in [-0.6_f32, 0.0, 0.6] {
                painter.circle_filled(at(-0.8, row), 1.1, ink);
                painter.line_segment([at(-0.4, row), at(1.0, row)], stroke);
            }
        }
        Glyph::Folder => {
            let body = egui::Rect::from_min_max(at(-1.0, -0.45), at(1.0, 0.85));
            painter.rect_stroke(body, CornerRadius::same(1), stroke, egui::StrokeKind::Middle);
            painter.line_segment([at(-1.0, -0.45), at(-1.0, -0.85)], stroke);
            painter.line_segment([at(-1.0, -0.85), at(-0.2, -0.85)], stroke);
            painter.line_segment([at(-0.2, -0.85), at(0.05, -0.45)], stroke);
        }
        Glyph::More => {
            for x in [-0.7_f32, 0.0, 0.7] {
                painter.circle_filled(at(x, 0.0), 1.2, ink);
            }
        }
        Glyph::App => {
            let frame = egui::Rect::from_min_max(at(-1.0, -0.8), at(1.0, 0.8));
            painter.rect_stroke(frame, CornerRadius::same(2), stroke, egui::StrokeKind::Middle);
            painter.line_segment([at(-1.0, -0.3), at(1.0, -0.3)], stroke);
        }
    }
}

pub fn caption(ui: &mut Ui, kit: &Kit, rect: egui::Rect, glyph: Glyph, label: &str, close: bool) -> Response {
    let c = &kit.c;
    let response = ui.interact(rect, ui.id().with(("caption", label)), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let hovered = response.hovered() || response.has_focus();
    let ground = match (hovered, close) {
        (true, true) => kit.ink(c.shell_close_ground),
        (true, false) => kit.ink(c.shell_hover_ground),
        _ => Color32::TRANSPARENT,
    };
    let radius = kit.radius(c.overlay_radius);
    let corner = if close { CornerRadius { ne: radius.ne, ..CornerRadius::ZERO } } else { CornerRadius::ZERO };
    ui.painter().rect_filled(rect, corner, ground);
    let ink = if hovered && close { kit.ink(c.shell_close_tint) } else { kit.ink(ColourRole::TextSecondary) };
    paint_glyph(ui.painter(), glyph, rect.center(), c.caption_glyph_size, ink);
    response.on_hover_text(label)
}

pub fn icon_button(ui: &mut Ui, kit: &Kit, glyph: Glyph, label: &str, side: f32, enabled: bool, badge: Option<usize>) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    let response = ui.add_enabled_ui(enabled, |ui| icon_button_at(ui, kit, rect, glyph, label)).inner;
    if let Some(count) = badge {
        let centre = egui::pos2(rect.right() - 5.0, rect.top() + 5.0);
        ui.painter().circle_filled(centre, 6.5, kit.ink(ColourRole::Accent));
        ui.painter().text(centre, egui::Align2::CENTER_CENTER, count.min(99).to_string(), kit.font(TypeRole::Micro), kit.ink(ColourRole::TextOnAccent));
    }
    response
}

pub fn icon_button_at(ui: &mut Ui, kit: &Kit, rect: egui::Rect, glyph: Glyph, label: &str) -> Response {
    let c = &kit.c;
    let response = ui.interact(rect, ui.id().with(("icon", label, rect.min.x.to_bits(), rect.min.y.to_bits())), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));
    if response.hovered() {
        ui.painter().rect_filled(rect, kit.radius(c.chip_radius), kit.ink(c.row_hover_band));
    }
    if response.has_focus() {
        chrome_controls::focus_ring(ui, c, &kit.tokens, rect, kit.radius(c.chip_radius));
    }
    let ink = if ui.is_enabled() { kit.ink(ColourRole::TextSecondary) } else { kit.ink(c.quiet_ink) };
    paint_glyph(ui.painter(), glyph, rect.center(), 12.0, ink);
    response.on_hover_text(label)
}

pub fn icon_label_button(ui: &mut Ui, kit: &Kit, glyph: Glyph, label: &str) -> Response {
    let response = button(ui, kit, Kind::Secondary, &format!("    {label}"), true);
    paint_glyph(ui.painter(), glyph, egui::pos2(response.rect.left() + 13.0, response.rect.center().y), 10.0, kit.ink(kit.c.button_ink));
    response
}

pub fn record_button(ui: &mut Ui, kit: &Kit) -> Response {
    let response = button(ui, kit, Kind::Secondary, "    Record", true);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Record"));
    ui.painter().circle_filled(egui::pos2(response.rect.left() + 13.0, response.rect.center().y), 3.5, kit.ink(ColourRole::TextNegative));
    response
}

pub fn chip(ui: &mut Ui, kit: &Kit, text: &str) -> Response {
    egui::Frame::new()
        .fill(kit.ink(ColourRole::FillControl))
        .corner_radius(kit.radius(kit.c.chip_radius))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| ui.label(kit.text(text, TypeRole::Label, ColourRole::TextSecondary)))
        .inner
}

pub fn switch(ui: &mut Ui, kit: &Kit, label: &str, on: bool, enabled: bool) -> Option<bool> {
    let c = &kit.c;
    let size = Vec2::new(c.switch_width, c.switch_height);
    let (rect, response) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, label));
    let radius = CornerRadius::same(whole(size.y / 2.0, f32::from(u8::MAX)) as u8);
    let band = if on { kit.ink(c.switch_on_band) } else { kit.ink(c.switch_band) };
    let painter = ui.painter();
    painter.rect_filled(rect, radius, band);
    if !on {
        painter.rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.switch_line)), egui::StrokeKind::Inside);
    }
    let knob = c.switch_knob_size / 2.0;
    let x = if on { rect.right() - c.switch_knob_inset - knob } else { rect.left() + c.switch_knob_inset + knob };
    painter.circle_filled(egui::pos2(x, rect.center().y), knob, kit.ink(c.switch_knob_tint));
    if response.has_focus() {
        chrome_controls::focus_ring(ui, c, &kit.tokens, rect, radius);
    }
    response.clicked().then_some(!on)
}

pub fn menu(ui: &mut Ui, kit: &Kit, id: egui::Id, anchor: egui::Rect, items: &[&str]) -> Option<usize> {
    let mut chosen = None;
    egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(egui::pos2(anchor.right() - 150.0, anchor.bottom() + 2.0)).show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(kit.ink(kit.c.overlay_plate))
            .stroke(Stroke::new(kit.c.control_stroke, kit.ink(kit.c.overlay_edge)))
            .corner_radius(kit.radius(kit.c.overlay_radius))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.set_min_width(150.0);
                for (at, item) in items.iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), egui::Sense::click());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, *item));
                    if response.hovered() {
                        ui.painter().rect_filled(rect, kit.radius(kit.c.chip_radius), kit.ink(kit.c.row_hover_band));
                    }
                    ui.painter().text(egui::pos2(rect.left() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, *item, kit.font(TypeRole::Label), kit.ink(kit.c.overlay_ink));
                    if response.clicked() {
                        chosen = Some(at);
                    }
                }
            });
    });
    chosen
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
