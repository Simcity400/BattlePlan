use std::sync::Arc;

use app_state::settings::{Motion, Settings};
use egui::{CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
use scene_style::{ColourRole, FamilyStyles, Mode, Scale, SpaceRole, Srgb8, Theme, ThemeInputs, Tokens, TypeRole};

pub use crate::components::colour;

fn radius(tokens: &Tokens, role: scene_style::RadiusRole) -> CornerRadius {
    CornerRadius::same(tokens.radius.get(role).round().clamp(0.0, f32::from(u8::MAX)) as u8)
}

fn margin(tokens: &Tokens, x: SpaceRole, y: SpaceRole) -> Margin {
    let at = |role| tokens.space.get(role).round().clamp(0.0, f32::from(i8::MAX)) as i8;
    Margin::symmetric(at(x), at(y))
}

pub fn font_id(tokens: &Tokens, role: TypeRole) -> FontId {
    let spec = tokens.type_scale.get(role);
    let family = if spec.tabular { FontFamily::Monospace } else { FontFamily::Proportional };
    FontId::new(spec.size, family)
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
    let spec = tokens.type_scale.get(role);
    egui::RichText::new(text).font(font_id(tokens, role)).color(ink).variation(b"wght", f32::from(spec.weight)).extra_letter_spacing(spec.tracking)
}

pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = Vec::new();
    for face in scene_text::bundled_fonts() {
        fonts.font_data.insert(face.name.to_owned(), Arc::new(egui::FontData::from_static(face.bytes)));
        names.push(face.name.to_owned());
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    for name in names.iter().rev() {
        proportional.insert(0, name.clone());
    }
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
    fonts
}

pub fn egui_style(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> egui::Style {
    let c = &styles.chrome;
    let ink = |role| colour(tokens, role);
    let line = c.control_stroke;
    let mut style = egui::Style::default();
    let mut visuals = if tokens.mode == Mode::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.override_text_color = Some(ink(ColourRole::TextPrimary));
    visuals.weak_text_color = Some(ink(c.quiet_ink));
    visuals.hyperlink_color = ink(ColourRole::AccentInk);
    visuals.warn_fg_color = ink(ColourRole::TextWarning);
    visuals.error_fg_color = ink(ColourRole::TextNegative);
    let chrome = chrome_fill(tokens);
    visuals.panel_fill = chrome;
    visuals.window_fill = ink(c.overlay_plate);
    visuals.window_stroke = Stroke::new(line, ink(c.overlay_line));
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
    style.visuals = visuals;
    style.text_styles = [
        (TextStyle::Small, font_id(tokens, c.group_font)),
        (TextStyle::Body, font_id(tokens, TypeRole::Body)),
        (TextStyle::Button, font_id(tokens, c.button_font)),
        (TextStyle::Heading, font_id(tokens, c.heading_font)),
        (TextStyle::Monospace, font_id(tokens, TypeRole::Data)),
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

pub fn chrome_fill(tokens: &Tokens) -> egui::Color32 {
    let surface = scene_style::GlassSurface::Chrome;
    let tier = if tokens.material(surface).solid { scene_style::GlassTier::Solid } else { scene_style::GlassTier::Flat };
    let tint = tokens.glass(tier, surface).tint;
    egui::Color32::from_rgba_unmultiplied(tint.srgb.r, tint.srgb.g, tint.srgb.b, scene_style::pack_alpha(tint.alpha))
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
}

impl Look {
    pub fn of(settings: &Settings, (system_dark, system_reduced): (bool, bool), pixels_per_point: f32) -> Self {
        Self { mode: theme_mode(settings, system_dark), appearance: settings.appearance.clone(), themes: settings.themes.clone(), scale: pixels_per_point.to_bits(), interface: settings.map.interface_scale, reduced: reduced(settings, system_reduced) }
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
