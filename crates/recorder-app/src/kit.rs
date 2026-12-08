use app_state::{
    document::Stored,
    settings::{Motion, Scheme, Settings},
};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Stroke, TextStyle, Ui, Vec2};
use scene_style::{ChromeStyle, ColourRole, FrameStyle, MissingStyle, Mode, RadiusRole, Scale, SpaceRole, Theme, Tokens, TypeRole};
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
    pub missing: MissingStyle,
    pub tokens: Tokens,
    pub reduced: bool,
}

pub use chrome_controls::Kind;

impl Kit {
    pub fn new(theme: &Theme, reduced: bool) -> Self {
        let unit = Scale::new(1.0).expect("one is a usable scale");
        let tokens = Tokens::resolve(theme, unit);
        let styles = tokens.styles();
        Self { c: styles.chrome.floating(), frame: styles.frame, missing: styles.missing, tokens, reduced }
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
        spacing.interact_size = egui::vec2(c.button_height, chrome_controls::metrics::button(c, chrome_controls::Density::Regular, chrome_controls::Size::Small).height);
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

}

pub fn button(ui: &mut Ui, kit: &Kit, kind: Kind, label: &str, enabled: bool) -> Response {
    let button = chrome_controls::Button::new(kind, chrome_controls::Size::Small, label).held(chrome_controls::Availability::held_if(!enabled, ""));
    chrome_controls::press(ui, &kit.c, &kit.tokens, chrome_controls::Density::Regular, &button)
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
    let choices = chrome_controls::segmented::Choices { name, current, options, availability: chrome_controls::Availability::held_if(!enabled, "") };
    chrome_controls::segmented::segmented(ui, &kit.c, &kit.tokens, chrome_controls::Density::Regular, &choices)
}

pub fn divider(ui: &mut Ui, kit: &Kit) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, kit.c.control_stroke), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, kit.ink(ColourRole::Hairline));
}

pub use chrome_controls::glyph::Icon;

fn icon_size(kit: &Kit) -> chrome_controls::metrics::IconButton {
    chrome_controls::metrics::icon_button(&kit.c, chrome_controls::Density::Regular)
}

pub fn icon_side(kit: &Kit) -> f32 {
    icon_size(kit).hit
}

pub fn caption(ui: &mut Ui, kit: &Kit, rect: egui::Rect, icon: Icon, label: &str, close: bool) -> Response {
    let c = &kit.c;
    let response = ui.interact(rect, ui.id().with(("caption", label)), egui::Sense::click());
    let ring = chrome_controls::focus::ring(&response);
    let hovered = response.hovered() || ring;
    let ground = match (hovered, close) {
        (true, true) => kit.ink(c.shell_close_ground),
        (true, false) => kit.ink(c.shell_hover_ground),
        _ => Color32::TRANSPARENT,
    };
    let radius = kit.radius(c.overlay_radius);
    let corner = if close { CornerRadius { ne: radius.ne, ..CornerRadius::ZERO } } else { CornerRadius::ZERO };
    ui.painter().rect_filled(rect, corner, ground);
    let ink = if hovered && close { kit.ink(c.shell_close_tint) } else { kit.ink(ColourRole::TextSecondary) };
    chrome_controls::glyph::paint(ui.painter(), egui::Rect::from_center_size(rect.center(), Vec2::splat(c.caption_glyph_size)), icon, ink);
    if ring {
        chrome_controls::focus::paint_ring(ui, c, &kit.tokens, rect, corner);
    }
    chrome_controls::access::button(&response, label, chrome_controls::Availability::Open);
    response.on_hover_text(label)
}

pub fn icon_button(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str, enabled: bool, badge: Option<usize>) -> Response {
    let response = chrome_controls::icon_button(ui, &kit.c, &kit.tokens, icon_size(kit), icon, label, chrome_controls::Availability::held_if(!enabled, ""));
    if let Some(count) = badge {
        let rect = response.rect;
        let reach = kit.font(TypeRole::Micro).size * 0.55;
        let centre = egui::pos2(rect.right() - reach * 0.6, rect.top() + reach * 0.6);
        ui.painter().circle_filled(centre, reach, kit.ink(ColourRole::Accent));
        ui.painter().text(centre, egui::Align2::CENTER_CENTER, count.min(99).to_string(), kit.font(TypeRole::Micro), kit.ink(ColourRole::TextOnAccent));
    }
    response.on_hover_text(label)
}

pub fn icon_button_at(ui: &mut Ui, kit: &Kit, rect: egui::Rect, icon: Icon, label: &str) -> Response {
    ui.put(rect, |ui: &mut Ui| icon_button(ui, kit, icon, label, true, None))
}

pub fn icon_label_button(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str) -> Response {
    let button = chrome_controls::Button::new(Kind::Secondary, chrome_controls::Size::Small, label).leading(icon);
    chrome_controls::press(ui, &kit.c, &kit.tokens, chrome_controls::Density::Regular, &button)
}

pub fn record_button(ui: &mut Ui, kit: &Kit) -> Response {
    let glyph = icon_size(kit).glyph;
    let button = chrome_controls::Button::new(Kind::Secondary, chrome_controls::Size::Small, "     Record");
    let response = chrome_controls::press(ui, &kit.c, &kit.tokens, chrome_controls::Density::Regular, &button);
    let pad = chrome_controls::metrics::button(&kit.c, chrome_controls::Density::Regular, chrome_controls::Size::Small).pad_x;
    ui.painter().circle_filled(egui::pos2(response.rect.left() + pad + glyph / 2.0, response.rect.center().y), glyph / 3.0, kit.ink(ColourRole::TextNegative));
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

pub fn switch_row(ui: &mut Ui, kit: &Kit, label: &str, on: bool, hover: Option<&str>) -> Option<bool> {
    let (response, to) = chrome_controls::switch::switch_row(ui, &kit.c, &kit.tokens, label, chrome_controls::Toggle::from(on), chrome_controls::Availability::Open);
    if let Some(hover) = hover {
        response.on_hover_text(hover);
    }
    to
}

const MENU_WIDTH: f32 = 150.0;

pub fn menu(ui: &mut Ui, kit: &Kit, id: egui::Id, anchor: egui::Rect, items: &[&str]) -> Option<usize> {
    let mut chosen = None;
    egui::Area::new(id).order(egui::Order::Foreground).fade_in(false).fixed_pos(egui::pos2(anchor.right() - MENU_WIDTH, anchor.bottom() + 2.0)).show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(ui.visuals().window_fill)
            .stroke(Stroke::new(kit.c.control_stroke, kit.ink(kit.c.overlay_edge)))
            .corner_radius(kit.radius(kit.c.overlay_radius))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(MENU_WIDTH);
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
