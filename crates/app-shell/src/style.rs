use std::sync::Arc;

use app_state::settings::{Motion, Settings};
use egui::{CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, Mode, Scale, SpaceRole, Srgb8, Theme, ThemeInputs, Tokens, TypeFamily, TypeRole, TypeStyle};

pub use crate::components::colour;

fn radius(tokens: &Tokens, role: scene_style::RadiusRole) -> CornerRadius {
    CornerRadius::same(tokens.radius.get(role).round().clamp(0.0, f32::from(u8::MAX)) as u8)
}

fn margin(tokens: &Tokens, x: SpaceRole, y: SpaceRole) -> Margin {
    let at = |role| tokens.space.get(role).round().clamp(0.0, f32::from(i8::MAX)) as i8;
    Margin::symmetric(at(x), at(y))
}

pub fn family_name(family: TypeFamily) -> &'static str {
    match family {
        TypeFamily::Interface => "interface",
        TypeFamily::Display => "display",
        TypeFamily::Tables => "tables",
        TypeFamily::Diagnostics => "diagnostics",
    }
}

pub fn font_of(tokens: &Tokens, spec: &TypeStyle) -> FontId {
    let family = match spec.family {
        TypeFamily::Interface => None,
        owned if tokens.typography.owns(owned) => Some(FontFamily::Name(family_name(owned).into())),
        _ => None,
    };
    let family = family.unwrap_or(if spec.tabular { FontFamily::Monospace } else { FontFamily::Proportional });
    FontId::new(spec.size, family)
}

pub fn font_id(tokens: &Tokens, role: TypeRole) -> FontId {
    font_of(tokens, &tokens.type_scale.get(role))
}

pub fn text_format(tokens: &Tokens, role: TypeRole, ink: egui::Color32) -> egui::TextFormat {
    let spec = tokens.type_scale.get(role);
    egui::TextFormat {
        font_id: font_id(tokens, role),
        extra_letter_spacing: spec.tracking,
        color: ink,
        coords: egui::epaint::text::VariationCoords::new([(b"wght", f32::from(spec.weight))]),
        ..Default::default()
    }
}

pub fn rich_text(tokens: &Tokens, text: impl Into<String>, role: TypeRole, ink: egui::Color32) -> egui::RichText {
    styled_text(tokens, text, &tokens.type_scale.get(role), ink)
}

pub fn styled_text(tokens: &Tokens, text: impl Into<String>, spec: &TypeStyle, ink: egui::Color32) -> egui::RichText {
    egui::RichText::new(text).font(font_of(tokens, spec)).color(ink).variation(b"wght", f32::from(spec.weight)).extra_letter_spacing(spec.tracking)
}

pub fn fonts() -> egui::FontDefinitions {
    fonts_for(&Default::default(), None)
}

pub fn fonts_for(families: &scene_text::Families, catalogue: Option<&scene_text::Catalogue>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = Vec::new();
    for face in scene_text::bundled_fonts() {
        fonts.font_data.insert(face.name.to_owned(), Arc::new(egui::FontData::from_static(face.bytes)));
        names.push(face.name.to_owned());
    }
    let mut chosen = [None, None, None, None];
    for (slot, family) in chosen.iter_mut().zip(families) {
        let Some(family) = family else { continue };
        let key = format!("chosen {family}");
        if !fonts.font_data.contains_key(&key) {
            let Some((bytes, index)) = catalogue.and_then(|catalogue| catalogue.regular(family)) else { continue };
            fonts.font_data.insert(key.clone(), Arc::new(egui::FontData { index, ..egui::FontData::from_owned(bytes) }));
        }
        *slot = Some(key);
    }
    let lead = |first: &Option<String>, rest: &[String]| first.iter().cloned().chain(rest.iter().cloned()).collect::<Vec<_>>();
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    for name in names.iter().rev() {
        proportional.insert(0, name.clone());
    }
    if let Some(name) = &chosen[TypeFamily::Interface.index()] {
        proportional.insert(0, name.clone());
    }
    let proportional = proportional.clone();
    let tabular = scene_text::tabular_primary_font().map(|bytes| {
        let name = "Inter latin tabular".to_owned();
        fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        name
    });
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    for name in names.iter().rev() {
        monospace.insert(0, name.clone());
    }
    if let Some(name) = tabular {
        monospace.insert(0, name);
    }
    if let Some(name) = &chosen[TypeFamily::Interface.index()] {
        monospace.insert(0, name.clone());
    }
    let tabular_list = monospace.clone();
    let inter_list = &proportional[usize::from(chosen[TypeFamily::Interface.index()].is_some())..];
    for family in [TypeFamily::Display, TypeFamily::Tables] {
        fonts.families.insert(FontFamily::Name(family_name(family).into()), lead(&chosen[family.index()], inter_list));
    }
    let mono = &tabular_list[usize::from(chosen[TypeFamily::Interface.index()].is_some())..];
    fonts.families.insert(FontFamily::Name(family_name(TypeFamily::Diagnostics).into()), lead(&chosen[TypeFamily::Diagnostics.index()], mono));
    fonts
}

pub fn typography(settings: &Settings) -> scene_style::Typography {
    let sizes = &settings.typography;
    let defaults = app_state::settings::Typography::default();
    let ratio = |size: u8, default: u8| f32::from(size) / f32::from(default);
    let drawn = settings.drawn_families();
    scene_style::Typography {
        interface: ratio(sizes.interface_size, defaults.interface_size),
        display: ratio(sizes.display_size, defaults.display_size),
        diagnostics: ratio(settings.drawn_diagnostics_size(), defaults.diagnostics_size),
        own: drawn.map(|family| family.is_some()),
    }
}

pub fn visuals(tokens: &Tokens, c: &ChromeStyle) -> egui::Visuals {
    let ink = |role| colour(tokens, role);
    let line = c.control_stroke;
    let mut visuals = if tokens.mode == Mode::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.override_text_color = Some(ink(ColourRole::TextPrimary));
    visuals.weak_text_color = Some(ink(c.quiet_ink));
    visuals.hyperlink_color = ink(ColourRole::AccentInk);
    visuals.warn_fg_color = ink(ColourRole::TextWarning);
    visuals.error_fg_color = ink(ColourRole::TextNegative);
    let chrome = chrome_fill(tokens);
    visuals.panel_fill = chrome;
    visuals.window_fill = paint(tokens.colour(c.overlay_plate).over(tokens.colour(c.overlay_ground)));
    visuals.window_stroke = Stroke::new(line, ink(c.overlay_edge));
    visuals.window_corner_radius = radius(tokens, c.overlay_radius);
    visuals.menu_corner_radius = radius(tokens, c.overlay_radius);
    visuals.extreme_bg_color = ink(c.button_band);
    visuals.text_edit_bg_color = Some(ink(c.button_band));
    visuals.faint_bg_color = ink(c.row_hover_band);
    visuals.code_bg_color = ink(c.button_band);
    visuals.selection.bg_fill = ink(c.row_selected_band);
    visuals.text_cursor.blink = false;
    visuals.selection.stroke = Stroke::new(c.focus_stroke, ink(c.focus_line));
    visuals.disabled_alpha = c.disabled_opacity;
    let control = radius(tokens, c.chip_radius);
    for (state, fill) in [
        (&mut visuals.widgets.noninteractive, chrome),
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
    visuals
}

pub fn egui_style(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> egui::Style {
    let c = &styles.chrome;
    let mut style = egui::Style { visuals: visuals(tokens, c), ..egui::Style::default() };
    style.text_styles = [
        (TextStyle::Small, font_id(tokens, c.group_font)),
        (TextStyle::Body, font_id(tokens, TypeRole::Body)),
        (TextStyle::Button, font_id(tokens, c.button_font)),
        (TextStyle::Heading, font_id(tokens, c.heading_font)),
        (TextStyle::Monospace, font_of(tokens, &tokens.diagnostics)),
    ]
    .into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = egui::vec2(c.button_gap, tokens.space.get(SpaceRole::Sm));
    spacing.button_padding = egui::vec2(c.button_pad_x, tokens.space.get(SpaceRole::Xs));
    spacing.window_margin = margin(tokens, SpaceRole::Lg, SpaceRole::Lg);
    spacing.menu_margin = margin(tokens, SpaceRole::Md, SpaceRole::Md);
    spacing.menu_width = c.menu_width;
    spacing.interact_size = egui::vec2(c.button_height, c.button_small_height);
    spacing.icon_width = styles.frame.icon_size;
    spacing.slider_width = c.menu_width;
    spacing.combo_width = c.combo_width;
    spacing.text_edit_width = c.menu_width;
    style.animation_time = if reduced { 0.0 } else { tokens.motion.hover.seconds() };
    if reduced {
        style.scroll_animation = egui::style::ScrollAnimation::none();
    }
    let bar = egui::style::ScrollStyle { bar_width: c.scroll_bar_width, ..egui::style::ScrollStyle::floating() };
    style.spacing.scroll = bar;
    style
}

fn paint(colour: scene_style::Colour) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(colour.srgb.r, colour.srgb.g, colour.srgb.b, scene_style::pack_alpha(colour.alpha))
}

pub fn chrome_fill(tokens: &Tokens) -> egui::Color32 {
    let surface = scene_style::GlassSurface::Chrome;
    let tier = if tokens.material(surface).solid { scene_style::GlassTier::Solid } else { scene_style::GlassTier::Flat };
    paint(tokens.glass(tier, surface).tint)
}

pub fn theme_mode(settings: &Settings, system_dark: bool) -> Mode {
    match settings.appearance.scheme {
        app_state::settings::Scheme::Light => Mode::Light,
        app_state::settings::Scheme::Dark => Mode::Dark,
        app_state::settings::Scheme::System if system_dark => Mode::Dark,
        app_state::settings::Scheme::System => Mode::Light,
    }
}

pub const CANVAS: &str = "canvas";
pub const ACCENT: &str = "accent";
pub const GLOW: &str = "glow";

fn inputs(settings: &Settings, mode: Mode) -> Result<ThemeInputs, String> {
    let look = &settings.appearance;
    let id = match mode {
        Mode::Dark => &look.dark_theme,
        Mode::Light => &look.light_theme,
    };
    let reference = ThemeInputs::reference(mode);
    let Some(custom) = settings.themes.iter().find(|theme| &theme.id == id) else { return Ok(ThemeInputs { contrast: look.contrast, ..reference }) };
    let values = match mode {
        Mode::Dark => &custom.dark,
        Mode::Light => &custom.light,
    };
    let read = |key: &str, fallback: Srgb8| match values.get(key) {
        Some(text) => Srgb8::from_hex(text).map_err(|_| format!("The theme “{}” gives {key} as “{text}”, which isn’t a #rrggbb colour.", custom.name)),
        None => Ok(fallback),
    };
    Ok(ThemeInputs { canvas: read(CANVAS, reference.canvas)?, accent: read(ACCENT, reference.accent)?, glow: read(GLOW, reference.glow)?, contrast: look.contrast, mode })
}

fn appearance(settings: &Settings) -> scene_style::Appearance {
    let look = &settings.appearance;
    scene_style::Appearance {
        glass: look.glass,
        chrome_glass: look.chrome_glass,
        radius: look.radius,
        chart_motion: match look.chart_motion {
            app_state::settings::ChartMotion::Snappy => scene_style::ChartMotion::Snappy,
            app_state::settings::ChartMotion::Smooth => scene_style::ChartMotion::Smooth,
            app_state::settings::ChartMotion::Cinematic => scene_style::ChartMotion::Cinematic,
        },
    }
}

pub fn built_in(settings: &Settings, mode: Mode) -> Theme {
    Theme::built_in(mode).with_appearance(&appearance(settings))
}

pub fn theme(settings: &Settings, mode: Mode) -> Result<Theme, String> {
    let inputs = inputs(settings, mode)?;
    if inputs == ThemeInputs::reference(mode) {
        return Ok(built_in(settings, mode));
    }
    let appearance = appearance(settings);
    Theme::custom(inputs).map(|theme| theme.with_appearance(&appearance)).map_err(|error| error.to_string())
}

pub fn reduced(settings: &Settings, system_reduced: bool) -> bool {
    match settings.appearance.motion {
        Motion::Reduced => true,
        Motion::Full => false,
        Motion::System => system_reduced,
    }
}

#[cfg(windows)]
pub fn system_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut animate: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the pointer, which points at a live i32 for the call.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0) };
    read != 0 && animate == 0
}

#[cfg(not(windows))]
pub fn system_reduced_motion() -> bool {
    false
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub mode: Mode,
    pub appearance: app_state::settings::Appearance,
    pub themes: Vec<app_state::settings::Theme>,
    pub scale: u32,
    pub interface: u16,
    pub reduced: bool,
    pub families: scene_text::Families,
    pub typography: scene_style::Typography,
}

impl Look {
    pub fn of(settings: &Settings, (system_dark, system_reduced): (bool, bool), pixels_per_point: f32) -> Self {
        Self {
            mode: theme_mode(settings, system_dark),
            appearance: settings.appearance.clone(),
            themes: settings.themes.clone(),
            scale: pixels_per_point.to_bits(),
            interface: settings.map.interface_scale,
            reduced: reduced(settings, system_reduced),
            families: settings.drawn_families(),
            typography: typography(settings),
        }
    }
}

pub struct Styled {
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub logical: Tokens,
    pub logical_styles: FamilyStyles,
}

pub fn styled(theme: &Theme, pixels_per_point: f32) -> Result<Styled, String> {
    let scale = Scale::new(pixels_per_point).map_err(|_| "The window reports no usable scale.")?;
    let unit = Scale::new(1.0).map_err(|_| "no unit scale")?;
    Ok(Styled { tokens: Tokens::resolve(theme, scale), styles: FamilyStyles::at(scale), logical: Tokens::resolve(theme, unit), logical_styles: FamilyStyles::at(unit) })
}

impl Styled {
    pub fn typed(self, typography: scene_style::Typography) -> Self {
        Self { tokens: self.tokens.typed(typography), logical: self.logical.typed(typography), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> scene_text::Catalogue {
        let tabular = scene_text::tabular_primary_font().expect("a tabular Inter");
        scene_text::Catalogue::named([("Test Tabular", Arc::new(tabular) as scene_text::FontData)])
    }

    fn width(fonts: egui::FontDefinitions, font: FontId, text: &str) -> f32 {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let pass = |measure: Option<(&FontId, &str)>| {
            let mut width = 0.0;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                if let Some((font, text)) = measure {
                    width = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE).size().x;
                }
            });
            out.textures_delta.clear();
            width
        };
        pass(None);
        let width = pass(Some((&font, text)));
        pass(None);
        width
    }

    #[test]
    fn the_chrome_draws_a_role_in_its_chosen_family_and_a_family_no_longer_installed_in_inter() {
        let catalogue = catalogue();
        let chosen: scene_text::Families = [Some("Test Tabular".into()), None, None, None];
        let body = FontId::new(12.0, FontFamily::Proportional);
        let inter = width(fonts(), body.clone(), "1111");
        let drawn = width(fonts_for(&chosen, Some(&catalogue)), body.clone(), "1111");
        assert!(drawn > inter + 1.0, "the interface family measures its own ones: {drawn} vs {inter}");
        let gone: scene_text::Families = [Some("A Font Since Removed".into()), Some("A Font Since Removed".into()), None, Some("A Font Since Removed".into())];
        let fallen = fonts_for(&gone, Some(&catalogue));
        let defaults = fonts();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            assert_eq!(fallen.families[&family], defaults.families[&family], "{family:?} falls back to Inter and says nothing");
        }
        assert_eq!(width(fallen, body, "1111"), inter);
    }

    #[test]
    fn each_role_maps_to_its_own_chrome_family_only_when_it_has_one_and_the_defaults_are_todays() {
        let tokens = Tokens::resolve(&Theme::built_in(Mode::Dark), Scale::new(1.0).unwrap());
        assert_eq!(font_id(&tokens, TypeRole::Title), FontId::new(tokens.type_scale.title.size, FontFamily::Proportional));
        assert_eq!(font_id(&tokens, TypeRole::Data), FontId::new(tokens.type_scale.data.size, FontFamily::Monospace));
        let style = egui_style(&tokens, &FamilyStyles::at(Scale::new(1.0).unwrap()), false);
        assert_eq!(style.text_styles[&TextStyle::Monospace], FontId::new(tokens.type_scale.data.size, FontFamily::Monospace), "the diagnostics report draws as it always has");
        let mut settings = Settings::default();
        settings.fonts.display = "Test Tabular".into();
        settings.fonts.diagnostics = "Test Tabular".into();
        settings.typography.advanced = true;
        settings.typography.display_size = 20;
        settings.typography.diagnostics_size = 8;
        let typed = tokens.clone().typed(typography(&settings));
        assert_eq!(font_id(&typed, TypeRole::Title), FontId::new(tokens.type_scale.title.size * 20.0 / 14.0, FontFamily::Name("display".into())));
        assert_eq!(font_id(&typed, TypeRole::Body), font_id(&tokens, TypeRole::Body), "the interface keeps Inter at its size");
        let style = egui_style(&typed, &FamilyStyles::at(Scale::new(1.0).unwrap()), false);
        assert_eq!(style.text_styles[&TextStyle::Monospace], FontId::new(tokens.type_scale.data.size * 8.0 / 12.0, FontFamily::Name("diagnostics".into())));
        let defs = fonts_for(&settings.drawn_families(), Some(&catalogue()));
        assert_eq!(defs.families[&FontFamily::Name("display".into())].first().map(String::as_str), Some("chosen Test Tabular"));
        assert_eq!(defs.families[&FontFamily::Name("diagnostics".into())].first().map(String::as_str), Some("chosen Test Tabular"));
    }
}
