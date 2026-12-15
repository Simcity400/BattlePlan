use app_state::{
    document::Stored,
    settings::{Motion, Scheme, Settings},
};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Stroke, Ui, Vec2};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, FrameStyle, GlassSurface, MissingStyle, Mode, RadiusRole, Scale, Theme, Tokens, TypeRole};
use std::sync::Arc;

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
    chrome_controls::text::last_resort_fonts(&mut fonts, scene_text::cjk_faces_ready().unwrap_or_default().iter().map(|face| (face.name.as_str(), (*face.data).as_ref(), face.index)));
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
    let wanted = match settings.appearance.scheme {
        Scheme::Light => Mode::Light,
        Scheme::Dark => Mode::Dark,
        Scheme::System if system_dark => Mode::Dark,
        Scheme::System => Mode::Light,
    };
    app_state::look::shown_mode(settings, wanted)
}

pub fn theme(settings: &Settings, mode: Mode) -> Theme {
    app_state::look::resolve(settings, mode).unwrap_or_else(|_| app_state::look::fallback(mode, settings.appearance.chart_motion))
}

pub fn reduced(settings: &Settings) -> bool {
    settings.appearance.motion == Motion::Reduced
}

pub fn type_factor(settings: &Settings) -> f32 {
    settings.typography.factor()
}

#[derive(Clone, Debug)]
pub struct Kit {
    pub c: ChromeStyle,
    pub frame: FrameStyle,
    pub missing: MissingStyle,
    pub tokens: Tokens,
    pub reduced: bool,
    pub type_factor: f32,
}

pub use chrome_controls::Kind;

impl Kit {
    pub fn new(theme: &Theme, reduced: bool, type_factor: f32) -> Self {
        let unit = Scale::new(1.0).expect("one is a usable scale");
        let typography = scene_style::Typography { interface: type_factor, display: type_factor, diagnostics: type_factor, ..scene_style::Typography::default() };
        let tokens = Tokens::resolve(theme, unit).typed(typography);
        let styles = tokens.styles();
        Self { c: styles.chrome.floating(), frame: styles.frame, missing: styles.missing, tokens, reduced, type_factor }
    }

    pub fn grown(&self, points: f32) -> f32 {
        points * self.type_factor.max(1.0)
    }

    pub fn status_theme(&self) -> chrome_controls::status::Theme<'_> {
        chrome_controls::status::Theme { chrome: &self.c, frame: &self.frame, tokens: &self.tokens }
    }

    pub fn ink(&self, role: ColourRole) -> Color32 {
        chrome_controls::text::colour(&self.tokens, role)
    }

    pub fn radius(&self, role: RadiusRole) -> CornerRadius {
        chrome_controls::text::radius(&self.tokens, role)
    }

    pub fn font(&self, role: TypeRole) -> FontId {
        chrome_controls::text::font_id(&self.tokens, role)
    }

    pub fn text(&self, text: impl Into<String>, font: TypeRole, ink: ColourRole) -> RichText {
        chrome_controls::text::rich_text(&self.tokens, text, font, self.ink(ink))
    }

    pub fn strong(&self, text: impl Into<String>, font: TypeRole, ink: ColourRole) -> RichText {
        self.text(text, font, ink).variation(b"wght", 600.0)
    }

    pub fn style(&self) -> egui::Style {
        let styles = FamilyStyles { chrome: self.c, ..self.tokens.styles() };
        let mut style = chrome_controls::style::egui_style(&self.tokens, &styles, self.reduced);
        style.visuals.panel_fill = self.background();
        style
    }

    pub fn background(&self) -> Color32 {
        self.ink(self.c.overlay_ground)
    }

    pub fn panel(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.background())
            .stroke(Stroke::new(self.c.control_stroke, self.ink(self.c.overlay_edge)))
    }

    pub fn card<R>(&self, ui: &mut Ui, margin: Margin, add: impl FnOnce(&mut Ui) -> R) -> R {
        let frame = chrome_controls::menu::surface_frame(&self.c, &self.tokens, self.tokens.material(GlassSurface::Panel)).inner_margin(margin);
        let shown = frame.show(ui, add);
        chrome_controls::menu::highlight(ui.painter(), frame, shown.response.rect, self.ink(self.frame.panel_highlight));
        shown.inner
    }
}

pub fn button(ui: &mut Ui, kit: &Kit, kind: Kind, label: &str, enabled: bool) -> Response {
    let button = chrome_controls::Button::new(kind, chrome_controls::Size::Small, label).held(chrome_controls::Availability::held_if(!enabled, ""));
    chrome_controls::press(ui, &kit.c, &kit.tokens, chrome_controls::Density::Regular, &button)
}

pub fn button_height(kit: &Kit) -> f32 {
    chrome_controls::metrics::button(&kit.c, chrome_controls::Density::Regular, chrome_controls::Size::Small).height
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

pub fn icon_size(kit: &Kit) -> chrome_controls::metrics::IconButton {
    chrome_controls::metrics::icon_button(&kit.c, chrome_controls::Density::Regular)
}

pub fn icon_side(kit: &Kit) -> f32 {
    icon_size(kit).hit
}

pub fn caption_width(kit: &Kit) -> f32 {
    chrome_controls::metrics::caption(&kit.c).hit
}

pub fn caption(ui: &Ui, kit: &Kit, rect: egui::Rect, icon: Icon, label: &str, close: bool) -> Response {
    chrome_controls::caption(ui, &kit.c, &kit.tokens, rect, icon, label, close).on_hover_text(label)
}

pub fn icon_button(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str, enabled: bool, badge: Option<usize>) -> Response {
    let response = chrome_controls::icon_button(ui, &kit.c, &kit.tokens, icon_size(kit), icon, label, chrome_controls::Availability::held_if(!enabled, ""));
    if let Some(count) = badge {
        chrome_controls::badge(ui, &kit.tokens, response.rect, count);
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
    let button = chrome_controls::Button::new(Kind::Secondary, chrome_controls::Size::Small, "Record").dot(ColourRole::TextNegative);
    chrome_controls::press(ui, &kit.c, &kit.tokens, chrome_controls::Density::Regular, &button)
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

pub fn menu(ui: &Ui, kit: &Kit, id: egui::Id, anchor: egui::Rect, items: &[&str]) -> Option<usize> {
    chrome_controls::menu::choices(ui.ctx(), &kit.c, &kit.tokens, id, anchor, items)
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
        assert_eq!(Kit::new(&reference, false, 1.0).tokens.mode, Mode::Dark);
        let mut custom = Settings::default();
        let mut mine = app_state::look::built_in_theme(app_state::look::built_in("lagoon").unwrap());
        mine.id = "mine".into();
        mine.name = "Mine".into();
        custom.themes.push(mine.clone());
        custom.appearance.theme = "mine".into();
        assert_eq!(theme(&custom, Mode::Dark), app_state::look::derive(&mine, Mode::Dark, custom.appearance.chart_motion).unwrap(), "the tray app draws the chosen theme");
        let mut light_only = custom.clone();
        light_only.themes = vec![mine.with_half(app_state::settings::Half::Dark, None)];
        assert_eq!(mode(&light_only, true), Mode::Light, "a light-only theme keeps the tray app light, as the replay app does");
        mine.dark.as_deref_mut().unwrap().canvas = "nonsense".into();
        custom.themes = vec![mine];
        assert_eq!(theme(&custom, Mode::Dark), theme(&Settings::default(), Mode::Dark), "a theme with an unreadable colour falls back to the built-in one");
    }

    #[test]
    fn the_panel_draws_its_text_at_the_replay_apps_font_size_and_widens_to_keep_its_room() {
        let reference = theme(&Settings::default(), Mode::Dark);
        let plain = Kit::new(&reference, false, type_factor(&Settings::default()));
        let mut larger = Settings::default();
        larger.typography.size = app_state::settings::TEXT_SIZE.end().round() as u8;
        let large = Kit::new(&reference, false, type_factor(&larger));
        for role in [TypeRole::Body, TypeRole::Label, plain.c.heading_font, plain.c.button_font] {
            let ratio = large.font(role).size / plain.font(role).size;
            assert!((ratio - 1.25).abs() < 0.05, "{role:?} grows with the Font Size setting, by {ratio}");
        }
        assert!(crate::panel::width(large.type_factor) > crate::panel::width(plain.type_factor), "larger text gets a wider panel");
        assert!(large.grown(36.0) > plain.grown(36.0), "rows sized for text grow with it");
        let mut smaller = Settings::default();
        smaller.typography.size = app_state::settings::TEXT_SIZE.start().round() as u8;
        assert_eq!(crate::panel::width(type_factor(&smaller)), crate::panel::WIDTH, "smaller text keeps the panel's width");
    }
}
