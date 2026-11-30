use std::sync::Arc;

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
use scene_style::{ColourRole, FamilyStyles, Mode, RadiusRole, SpaceRole, StrokeRole, Tokens, TypeRole};

use crate::dashboard::Grid;

pub const INTER: &str = "Inter";
const FACES: [&[u8]; 2] = [include_bytes!("../../scene-text/fonts/Inter-latin.ttf"), include_bytes!("../../scene-text/fonts/Inter-latin-ext.ttf")];

pub fn colour(tokens: &Tokens, role: ColourRole) -> Color32 {
    let c = tokens.colour(role);
    Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

fn radius(tokens: &Tokens, role: RadiusRole) -> CornerRadius {
    CornerRadius::same(tokens.radius.get(role).round().clamp(0.0, f32::from(u8::MAX)) as u8)
}

fn margin(tokens: &Tokens, x: SpaceRole, y: SpaceRole) -> Margin {
    let at = |role| tokens.space.get(role).round().clamp(0.0, f32::from(i8::MAX)) as i8;
    Margin::symmetric(at(x), at(y))
}

fn font(tokens: &Tokens, role: TypeRole) -> FontId {
    FontId::new(tokens.type_scale.get(role).size, FontFamily::Proportional)
}

pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = Vec::new();
    for (at, face) in FACES.iter().enumerate() {
        let name = format!("{INTER}-{at}");
        fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_static(face)));
        names.push(name);
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(family).or_default();
        for name in names.iter().rev() {
            list.insert(0, name.clone());
        }
    }
    fonts
}

pub fn egui_style(tokens: &Tokens, styles: &FamilyStyles) -> egui::Style {
    let ink = |role| colour(tokens, role);
    let hairline = tokens.stroke.get(StrokeRole::Hairline);
    let mut style = egui::Style::default();
    let mut visuals = if tokens.mode == Mode::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.override_text_color = Some(ink(ColourRole::TextPrimary));
    visuals.weak_text_color = Some(ink(ColourRole::TextSecondary));
    visuals.hyperlink_color = ink(ColourRole::AccentInk);
    visuals.warn_fg_color = ink(ColourRole::TextWarning);
    visuals.error_fg_color = ink(ColourRole::TextNegative);
    visuals.panel_fill = ink(ColourRole::GlassChromeFlat);
    visuals.window_fill = ink(ColourRole::GlassOverlayFlat);
    visuals.window_stroke = Stroke::new(hairline, ink(ColourRole::GlassEdge));
    visuals.window_corner_radius = radius(tokens, RadiusRole::Overlay);
    visuals.menu_corner_radius = radius(tokens, RadiusRole::Overlay);
    visuals.extreme_bg_color = ink(ColourRole::FillControl);
    visuals.faint_bg_color = ink(ColourRole::RowHover);
    visuals.code_bg_color = ink(ColourRole::FillControl);
    visuals.selection.bg_fill = ink(ColourRole::AccentSoft);
    visuals.selection.stroke = Stroke::new(tokens.stroke.get(StrokeRole::Focus), ink(ColourRole::FocusRing));
    let control = radius(tokens, RadiusRole::Chip);
    for (state, fill) in [
        (&mut visuals.widgets.noninteractive, ColourRole::GlassChromeFlat),
        (&mut visuals.widgets.inactive, ColourRole::FillControl),
        (&mut visuals.widgets.hovered, ColourRole::FillControlHover),
        (&mut visuals.widgets.active, ColourRole::FillPress),
        (&mut visuals.widgets.open, ColourRole::FillPress),
    ] {
        state.bg_fill = ink(fill);
        state.weak_bg_fill = ink(fill);
        state.bg_stroke = Stroke::new(hairline, ink(ColourRole::HairlineStrong));
        state.fg_stroke = Stroke::new(hairline, ink(ColourRole::TextPrimary));
        state.corner_radius = control;
        state.expansion = 0.0;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(hairline, ink(ColourRole::Hairline));
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(hairline, ink(ColourRole::TextSecondary));
    style.visuals = visuals;
    style.text_styles = [
        (TextStyle::Small, font(tokens, TypeRole::Label)),
        (TextStyle::Body, font(tokens, TypeRole::Body)),
        (TextStyle::Button, font(tokens, TypeRole::Ui)),
        (TextStyle::Heading, font(tokens, TypeRole::Title)),
        (TextStyle::Monospace, FontId::new(tokens.type_scale.get(TypeRole::Data).size, FontFamily::Monospace)),
    ]
    .into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = egui::vec2(tokens.space.get(SpaceRole::Md), tokens.space.get(SpaceRole::Sm));
    spacing.button_padding = egui::vec2(tokens.space.get(SpaceRole::Md), tokens.space.get(SpaceRole::Xs));
    spacing.window_margin = margin(tokens, SpaceRole::Lg, SpaceRole::Lg);
    spacing.menu_margin = margin(tokens, SpaceRole::Md, SpaceRole::Md);
    spacing.interact_size = egui::vec2(styles.frame.hit_target, styles.frame.control_height);
    spacing.icon_width = styles.frame.icon_size;
    spacing.slider_width = styles.frame.menu_width;
    style.animation_time = tokens.motion.hover.seconds();
    style.spacing.scroll = egui::style::ScrollStyle { bar_width: tokens.space.get(SpaceRole::Sm), ..egui::style::ScrollStyle::floating() };
    style
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub bar: f32,
    pub pad: f32,
    pub gap: f32,
    pub grid: Grid,
}

impl Metrics {
    pub fn of(tokens: &Tokens, styles: &FamilyStyles) -> Self {
        Self {
            bar: styles.frame.header_height,
            pad: tokens.space.get(SpaceRole::Lg),
            gap: tokens.space.get(SpaceRole::Sm),
            grid: Grid { row: tokens.space.get(SpaceRole::Xxl), gap: tokens.space.get(SpaceRole::Sm) },
        }
    }
}

pub fn theme_mode(settings: &app_state::settings::Settings, system_dark: bool) -> Mode {
    match settings.appearance.scheme {
        app_state::settings::Scheme::Light => Mode::Light,
        app_state::settings::Scheme::Dark => Mode::Dark,
        app_state::settings::Scheme::System if system_dark => Mode::Dark,
        app_state::settings::Scheme::System => Mode::Light,
    }
}
