use std::sync::Arc;

use app_state::settings::{Motion, Settings};
use egui::{CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, Mode, Scale, SpaceRole, Theme, Tokens, TypeFamily, TypeRole, TypeStyle};

pub fn colour(tokens: &Tokens, role: ColourRole) -> egui::Color32 {
    let c = tokens.colour(role);
    egui::Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

pub fn backdrop_veil(c: &ChromeStyle, contrast: u8, glass: u8) -> f32 {
    let along = |value: u8, range: std::ops::RangeInclusive<u8>| f32::from(value.clamp(*range.start(), *range.end()) - range.start()) / f32::from((range.end() - range.start()).max(1));
    let reach = f32::midpoint(along(contrast, app_state::look::CONTRAST), along(glass, app_state::look::GLASS));
    c.backdrop_image_veil_min_opacity + (c.backdrop_image_veil_max_opacity - c.backdrop_image_veil_min_opacity) * reach
}

pub fn backdrop_image(theme: &app_state::settings::Theme, mode: Mode, pixels: Option<&crate::theme_file::Pixels>) -> Option<scene_render::BackdropImage> {
    let app_state::settings::Backdrop::Image(name) = &theme.style.backdrop else { return None };
    let half = theme.half(if mode == Mode::Dark { app_state::settings::Half::Dark } else { app_state::settings::Half::Light });
    let chrome = FamilyStyles::at(Scale::ONE).chrome;
    pixels.filter(|held| held.name == *name).map(|held| scene_render::BackdropImage { name: held.name.clone(), size: held.size, rgba: Arc::clone(&held.rgba), veil: backdrop_veil(&chrome, half.contrast, theme.style.glass) })
}

pub fn divider(box_px: scene_marks::Rect, hairline: f32) -> scene_marks::Rect {
    let (x1, y1) = (box_px.x1.round(), box_px.y1.round());
    if box_px.width() >= box_px.height() {
        scene_marks::Rect::new(box_px.x0.round(), y1 - hairline, x1, y1)
    } else {
        scene_marks::Rect::new(x1 - hairline, box_px.y0.round(), x1, y1)
    }
}

pub fn backdrop(tokens: &Tokens,image: Option<scene_render::BackdropImage>) -> scene_render::BackdropSpec {
    let mut spec = app_capture::look(tokens).backdrop;
    if tokens.appearance.backdrop == scene_style::BackdropStyle::Solid {
        spec.lights.clear();
    }
    spec.image = image;
    spec
}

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
        TypeFamily::Figures => "figures",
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

pub const SYMBOL_FALLBACK: &str = "Manrope";

pub fn fonts_for(families: &scene_text::Families, catalogue: Option<&scene_text::Catalogue>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = Vec::new();
    for face in scene_text::bundled_fonts() {
        fonts.font_data.insert(face.name.to_owned(), Arc::new(egui::FontData::from_static(face.bytes)));
        names.push(face.name.to_owned());
    }
    if let Some(face) = scene_text::theme_faces().iter().find(|face| face.family == SYMBOL_FALLBACK) {
        let name = format!("{SYMBOL_FALLBACK} symbols");
        fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_static(face.bytes)));
        names.push(name);
    }
    let mut chosen = [None, None, None, None, None];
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
    for family in [TypeFamily::Diagnostics, TypeFamily::Figures] {
        fonts.families.insert(FontFamily::Name(family_name(family).into()), lead(&chosen[family.index()], mono));
    }
    fonts
}

pub fn families(theme: &app_state::settings::Theme) -> scene_text::Families {
    let [titles, text, figures] = app_state::look::fonts(theme);
    [text.clone(), titles, text, None, figures]
}

pub fn typography(settings: &Settings, families: &scene_text::Families) -> scene_style::Typography {
    let size = f32::from(settings.typography.size) / f32::from(app_state::settings::Typography::default().size);
    scene_style::Typography { interface: size, display: size, diagnostics: size, own: families.clone().map(|family| family.is_some()) }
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

pub fn paint(colour: scene_style::Colour) -> egui::Color32 {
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

pub fn built_in(settings: &Settings, mode: Mode) -> Theme {
    app_state::look::fallback(mode, settings.appearance.chart_motion)
}

pub fn theme(settings: &Settings, mode: Mode) -> Result<Theme, String> {
    app_state::look::resolve(settings, mode)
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
    pub theme: app_state::settings::Theme,
    pub scale: u32,
    pub interface: u16,
    pub reduced: bool,
    pub families: scene_text::Families,
    pub typography: scene_style::Typography,
    pub design: u64,
}

impl Look {
    pub fn of(settings: &Settings, (system_dark, system_reduced): (bool, bool), pixels_per_point: f32) -> Self {
        let theme = app_state::look::chosen(settings);
        let families = families(&theme);
        Self {
            mode: theme_mode(settings, system_dark),
            appearance: settings.appearance.clone(),
            typography: typography(settings, &families),
            families,
            theme,
            scale: pixels_per_point.to_bits(),
            interface: settings.map.interface_scale,
            reduced: reduced(settings, system_reduced),
            design: scene_style::live::generation(),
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
    let (tokens, logical) = (Tokens::resolve(theme, scale), Tokens::resolve(theme, unit));
    Ok(Styled { styles: tokens.styles(), logical_styles: logical.styles(), tokens, logical })
}

impl Styled {
    pub fn typed(self, typography: scene_style::Typography) -> Self {
        Self { tokens: self.tokens.typed(typography), logical: self.logical.typed(typography), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chrome_fonts_draw_the_arrow_a_pair_is_named_with() {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let id = egui::FontId::new(12.0, family.clone());
            assert!(ctx.fonts_mut(|f| f.has_glyphs(&id, "German Reich \u{2192} Greater Italy \u{203a} \u{2265}")), "{family:?} draws the pair arrow in hover cards");
        }
    }

    #[test]
    fn an_image_backdrop_is_veiled_more_as_contrast_and_glass_rise() {
        let c = FamilyStyles::at(Scale::new(1.0).expect("a unit scale")).chrome;
        let (low, high) = (*app_state::look::CONTRAST.start(), *app_state::look::CONTRAST.end());
        let (clear, frosted) = (*app_state::look::GLASS.start(), *app_state::look::GLASS.end());
        assert_eq!(backdrop_veil(&c, low, clear), c.backdrop_image_veil_min_opacity);
        assert_eq!(backdrop_veil(&c, high, frosted), c.backdrop_image_veil_max_opacity);
        let reference = backdrop_veil(&c, app_state::look::REFERENCE_CONTRAST, 78);
        assert!(c.backdrop_image_veil_min_opacity < reference && reference < c.backdrop_image_veil_max_opacity, "{reference}");
        assert!(backdrop_veil(&c, high, clear) > backdrop_veil(&c, low, clear) && backdrop_veil(&c, low, frosted) > backdrop_veil(&c, low, clear));
        let doubled = FamilyStyles::at(Scale::new(2.0).expect("a double scale")).chrome;
        assert_eq!(backdrop_veil(&doubled, high, frosted), backdrop_veil(&c, high, frosted), "the veil is an opacity, so a window and an export at another scale veil alike");
    }

    #[test]
    fn a_divider_is_one_device_pixel_on_its_box_far_edge_so_the_bar_rule_meets_the_sidebar_edge() {
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| scene_marks::Rect::new(x0, y0, x1, y1);
        for s in [1.0_f32, 1.25, 1.5, 2.0] {
            let (side_x1, main_y0) = (227.0, 125.0);
            let rule = divider(r(side_x1 * s, (main_y0 - 1.0) * s, 1600.0 * s, main_y0 * s), 1.0);
            let edge = divider(r((side_x1 - 1.0) * s, 0.0, side_x1 * s, 1000.0 * s), 1.0);
            assert_eq!((rule.height(), edge.width()), (1.0, 1.0), "one device pixel at {s}x");
            assert_eq!((rule.y1, edge.x1), ((main_y0 * s).round(), (side_x1 * s).round()), "each ends on its box's far edge at {s}x");
            assert_eq!(rule.x0, edge.x1, "the bar's rule starts where the sidebar's edge ends at {s}x");
        }
    }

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
        let chosen: scene_text::Families = [Some("Test Tabular".into()), None, None, None, None];
        let body = FontId::new(12.0, FontFamily::Proportional);
        let inter = width(fonts(), body.clone(), "1111");
        let drawn = width(fonts_for(&chosen, Some(&catalogue)), body.clone(), "1111");
        assert!(drawn > inter + 1.0, "the interface family measures its own ones: {drawn} vs {inter}");
        let gone: scene_text::Families = [Some("A Font Since Removed".into()), Some("A Font Since Removed".into()), None, None, Some("A Font Since Removed".into())];
        let fallen = fonts_for(&gone, Some(&catalogue));
        let defaults = fonts();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            assert_eq!(fallen.families[&family], defaults.families[&family], "{family:?} falls back to Inter and says nothing");
        }
        assert_eq!(width(fallen, body, "1111"), inter);
    }

    #[test]
    fn a_theme_s_titles_text_and_figures_fonts_draw_their_roles_and_the_bundled_faces_are_found() {
        let atlas = app_state::look::built_in_theme(app_state::look::built_in("atlas").unwrap());
        let families = families(&atlas);
        assert_eq!(families, [Some("Source Serif 4".into()), Some("Fraunces".into()), Some("Source Serif 4".into()), None, Some("IBM Plex Mono".into())]);
        let tokens = Tokens::resolve(&Theme::built_in(Mode::Dark), Scale::new(1.0).unwrap()).typed(typography(&Settings::default(), &families));
        assert_eq!(font_id(&tokens, TypeRole::Title).family, FontFamily::Name("display".into()));
        assert_eq!(font_id(&tokens, TypeRole::Data).family, FontFamily::Name("figures".into()), "tabular roles draw in the Figures font");
        assert_eq!(font_id(&tokens, TypeRole::Body).family, FontFamily::Proportional);
        let bundled = scene_text::Catalogue::bundled();
        for name in ["Fraunces", "Source Serif 4", "IBM Plex Mono", "IBM Plex Sans Condensed", "Space Grotesk", "Space Mono", "Manrope"] {
            assert!(bundled.regular(name).is_some(), "{name} is bundled");
        }
        let defs = fonts_for(&families, Some(&bundled));
        assert_eq!(defs.families[&FontFamily::Name("figures".into())].first().map(String::as_str), Some("chosen IBM Plex Mono"));
        let plain = app_state::look::built_in_theme(app_state::look::reference());
        assert_eq!(families_of(&plain), [None, None, None, None, None], "BattlePlan draws Inter everywhere");
        let mut bigger = Settings::default();
        bigger.typography.size = 20;
        assert_eq!(typography(&bigger, &families_of(&plain)).interface, 20.0 / 16.0);
    }

    fn families_of(theme: &app_state::settings::Theme) -> scene_text::Families {
        families(theme)
    }
}
