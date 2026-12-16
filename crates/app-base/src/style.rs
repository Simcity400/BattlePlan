use std::sync::Arc;

use app_state::settings::{Motion, Settings};
use egui::FontFamily;
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeFamily};

pub use chrome_controls::style::{chrome_fill, egui_style, paint, text_format, visuals};
pub use chrome_controls::text::{colour, family_name, font_id, font_of, rich_text, styled_text};

pub fn backdrop_image(ground: &app_state::settings::Ground, pixels: &[crate::theme_file::Pixels], pixels_per_point: f32) -> Option<scene_render::BackdropImage> {
    let app_state::settings::Backdrop::Image(name) = &ground.backdrop else { return None };
    pixels.iter().find(|held| held.name == *name).map(|held| scene_render::BackdropImage {
        name: held.name.clone(),
        size: held.size,
        rgba: Arc::clone(&held.rgba),
        dim: app_state::look::dim_share(ground.image.dim),
        blur: f32::from(ground.image.blur) * pixels_per_point,
    })
}

fn lit(ground: &app_state::settings::Ground) -> bool {
    ground.backdrop == app_state::settings::Backdrop::Ambient
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageGround {
    pub lit: bool,
    pub image: Option<scene_render::BackdropImage>,
}

impl Default for PageGround {
    fn default() -> Self {
        Self { lit: true, image: None }
    }
}

impl PageGround {
    pub fn of(ground: &app_state::settings::Ground, pixels: &[crate::theme_file::Pixels]) -> Self {
        Self { lit: lit(ground), image: backdrop_image(ground, pixels, 1.0) }
    }

    pub fn spec(&self, tokens: &Tokens, pixels_per_point: f32) -> scene_render::BackdropSpec {
        let mut spec = scene_render::BackdropSpec::ambient(&tokens.backdrop_lit(true), tokens.glass_saturation);
        spec.lit = self.lit;
        spec.image = self.image.clone().map(|image| scene_render::BackdropImage { blur: image.blur * pixels_per_point, ..image });
        spec
    }
}

pub fn backdrop(tokens: &Tokens, ground: &app_state::settings::Ground, pixels: &[crate::theme_file::Pixels], pixels_per_point: f32) -> scene_render::BackdropSpec {
    PageGround::of(ground, pixels).spec(tokens, pixels_per_point)
}

pub fn with_main(mut spec: scene_render::BackdropSpec, theme: &app_state::settings::Theme, pixels: &[crate::theme_file::Pixels], rect: Option<scene_marks::Rect>, pixels_per_point: f32) -> scene_render::BackdropSpec {
    spec.main = theme.style.main.as_ref().zip(rect).map(|(main, rect)| scene_render::MainGround { rect: [rect.x0, rect.y0, rect.x1, rect.y1], lit: lit(main), image: backdrop_image(main, pixels, pixels_per_point) });
    spec
}

pub fn divider(box_px: scene_marks::Rect, hairline: f32) -> scene_marks::Rect {
    let (x1, y1) = (box_px.x1.round(), box_px.y1.round());
    if box_px.width() >= box_px.height() {
        scene_marks::Rect::new(box_px.x0.round(), y1 - hairline, x1, y1)
    } else {
        scene_marks::Rect::new(x1 - hairline, box_px.y0.round(), x1, y1)
    }
}

pub fn fonts() -> egui::FontDefinitions {
    dashboard_base::stamps::span("fonts: egui definitions", || fonts_for(&Default::default(), None))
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
    let tabular = dashboard_base::stamps::span("fonts: tabular primary", scene_text::tabular_primary_font).map(|bytes| {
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
    chrome_controls::text::last_resort_fonts(&mut fonts, scene_text::cjk_faces_ready().unwrap_or_default().iter().map(|face| (face.name.as_str(), (*face.data).as_ref(), face.index)));
    fonts
}

pub fn families(theme: &app_state::settings::Theme) -> scene_text::Families {
    let [titles, text, figures] = app_state::look::fonts(theme);
    [text.clone(), titles, text, None, figures]
}

pub fn typography(settings: &Settings, families: &scene_text::Families) -> scene_style::Typography {
    let size = settings.typography.factor();
    scene_style::Typography { interface: size, display: size, diagnostics: size, own: families.clone().map(|family| family.is_some()) }
}

pub fn theme_mode(settings: &Settings, system_dark: bool) -> Mode {
    let wanted = match settings.appearance.scheme {
        app_state::settings::Scheme::Light => Mode::Light,
        app_state::settings::Scheme::Dark => Mode::Dark,
        app_state::settings::Scheme::System if system_dark => Mode::Dark,
        app_state::settings::Scheme::System => Mode::Light,
    };
    app_state::look::shown_mode(settings, wanted)
}

fn chosen_by(theme: Theme, settings: &Settings) -> Theme {
    theme.with_smooth_numbers(settings.appearance.smooth_numbers).with_raw_recorded(settings.appearance.country_colours == app_state::settings::CountryColours::Raw).with_centred(settings.appearance.expanded_align == app_state::settings::ExpandedAlign::TopCentre)
        .with_saturation(settings.appearance.saturation())
}

pub fn built_in(settings: &Settings, mode: Mode) -> Theme {
    chosen_by(app_state::look::fallback(mode, settings.appearance.chart_motion), settings)
}

pub fn theme(settings: &Settings, mode: Mode) -> Result<Theme, String> {
    app_state::look::resolve(settings, mode).map(|theme| chosen_by(theme, settings))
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
    use egui::FontId;
    use scene_style::TypeRole;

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
