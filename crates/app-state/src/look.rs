use scene_style::{BuiltInTheme, Colour, ColourRole, Corners as DrawnCorners, FloatingSurface, Mode, Overrides, Radii, RadiusRole, Srgb8, ThemeInputs};
use widget_data::format::percent_text;

use crate::settings::{Backdrop, ChartMotion, Corner, CornerRole, Corners, Ground, Half, ImageLook, Panels, Pattern, Settings, Theme, ThemeFonts, ThemeHalf, ThemeStyle};

pub(crate) const REFERENCE_CONTRAST: u8 = ThemeInputs::DARK.contrast as u8;
pub const CONTRAST: std::ops::RangeInclusive<u8> = 50..=100;
pub const GLASS: std::ops::RangeInclusive<u8> = 40..=100;
pub const OPACITY: std::ops::RangeInclusive<u8> = scene_style::Appearance::OPACITY;
pub const CORNER_SCALE: std::ops::RangeInclusive<u16> = 0..=200;
pub const CORNER_MAX: u8 = DrawnCorners::ROLE_MAX as u8;
pub const BUNDLED_FONT: &str = "Inter";
pub const DIM: std::ops::RangeInclusive<u8> = 0..=90;
pub const DIM_DEFAULT: u8 = 55;
pub const BLUR: std::ops::RangeInclusive<u8> = 0..=40;

pub fn dim_share(dim: u8) -> f32 {
    f32::from(dim.min(*DIM.end())) / 100.0
}

pub fn stored_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':']) && name.len() <= 255
}

pub fn built_ins() -> impl Iterator<Item = &'static BuiltInTheme> {
    BuiltInTheme::all().iter()
}

pub fn reference() -> &'static BuiltInTheme {
    BuiltInTheme::reference()
}

pub fn built_in(id: &str) -> Option<&'static BuiltInTheme> {
    BuiltInTheme::find(id)
}

pub fn mode(half: Half) -> Mode {
    match half {
        Half::Dark => Mode::Dark,
        Half::Light => Mode::Light,
    }
}

pub fn half(mode: Mode) -> Half {
    match mode {
        Mode::Dark => Half::Dark,
        Mode::Light => Half::Light,
    }
}

pub fn hex_of(colour: Colour) -> String {
    format!("#{:02X}{:02X}{:02X}", colour.srgb.r, colour.srgb.g, colour.srgb.b)
}

pub fn opacity_of(colour: Colour) -> String {
    percent_text((colour.alpha * 100.0).round())
}

pub fn typed_hex(text: &str, alpha: f32) -> Option<Colour> {
    let parsed = parse_colour(text.trim()).ok()?;
    Some(if parsed.alpha < 1.0 { parsed } else { Colour::new(parsed.srgb, alpha) })
}

pub fn typed_opacity(text: &str, base: Colour) -> Option<Colour> {
    let value: f32 = text.trim().trim_end_matches('%').trim().parse().ok().filter(|value: &f32| value.is_finite())?;
    Some(Colour::new(base.srgb, (value / 100.0).clamp(0.0, 1.0)))
}

pub fn colour_text(colour: Colour) -> String {
    let Srgb8 { r, g, b } = colour.srgb;
    if colour.alpha >= 1.0 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r},{g},{b},{})", (f64::from(colour.alpha) * 1000.0).round() / 1000.0)
    }
}

pub fn parse_colour(text: &str) -> Result<Colour, String> {
    let text = text.trim();
    if let Ok(srgb) = Srgb8::from_hex(text) {
        return Ok(Colour::opaque(srgb));
    }
    let inner = text.strip_prefix("rgba(").and_then(|rest| rest.strip_suffix(')')).ok_or_else(|| format!("“{text}” isn’t a #rrggbb or rgba(r,g,b,a) colour"))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    let channel = |at: usize| parts.get(at).and_then(|part| part.parse::<u8>().ok());
    let alpha = parts.get(3).and_then(|part| part.parse::<f32>().ok()).filter(|alpha| (0.0..=1.0).contains(alpha));
    match (parts.len(), channel(0), channel(1), channel(2), alpha) {
        (4, Some(r), Some(g), Some(b), Some(alpha)) => Ok(Colour::new(Srgb8::new(r, g, b), alpha)),
        _ => Err(format!("“{text}” isn’t a #rrggbb or rgba(r,g,b,a) colour")),
    }
}

const RETIRED_COLOUR: &str = "table-hover";

pub fn role_named(name: &str) -> Option<ColourRole> {
    ColourRole::ALL.into_iter().find(|role| role.name() == name)
}

fn corner_role(role: CornerRole) -> RadiusRole {
    match role {
        CornerRole::Panel => RadiusRole::Panel,
        CornerRole::Overlay => RadiusRole::Overlay,
        CornerRole::Control => RadiusRole::Control,
        CornerRole::Chip => RadiusRole::Chip,
        CornerRole::Mark => RadiusRole::Mark,
        CornerRole::Round => RadiusRole::Round,
    }
}

fn corner_of(radius: f32) -> Corner {
    if DrawnCorners::round(radius) { Corner::Round } else { Corner::Points(radius.round().clamp(0.0, f32::from(CORNER_MAX)) as u8) }
}

fn half_of(built: &BuiltInTheme, mode: Mode) -> ThemeHalf {
    let half = built.half(mode);
    let colour = |srgb: Srgb8| colour_text(Colour::opaque(srgb));
    ThemeHalf {
        canvas: colour(half.inputs.canvas),
        accent: colour(half.inputs.accent),
        glow: colour(half.inputs.glow),
        contrast: half.inputs.contrast.round() as u8,
        colours: half.colours.iter().map(|&(role, value)| (role.name().to_owned(), colour_text(value))).collect(),
        series: half.series.iter().enumerate().map(|(slot, &srgb)| (slot, colour(srgb))).collect(),
    }
}

pub fn built_in_theme(built: &BuiltInTheme) -> Theme {
    let style = &built.style;
    let corners = CornerRole::ALL.into_iter().fold(
        Corners { scale: style.corners.scale.round() as u16, panel: Corner::Round, overlay: Corner::Round, control: Corner::Round, chip: Corner::Round, mark: Corner::Round, round: Corner::Round },
        |corners, role| corners.with(role, corner_of(style.corners.radii.get(corner_role(role)))),
    );
    Theme {
        id: built.id.to_owned(),
        name: built.name.to_owned(),
        dark: Some(Box::new(half_of(built, Mode::Dark))),
        light: Some(Box::new(half_of(built, Mode::Light))),
        style: Box::new(ThemeStyle {
            backdrop: match style.backdrop {
                scene_style::BackdropStyle::Ambient | scene_style::BackdropStyle::Image => Backdrop::Ambient,
                scene_style::BackdropStyle::Solid => Backdrop::Solid,
                scene_style::BackdropStyle::Clear => Backdrop::Clear,
            },
            image: ImageLook::default(),
            main: None,
            pattern: match style.pattern {
                scene_style::Pattern::None => Pattern::None,
                scene_style::Pattern::Grid => Pattern::Grid,
                scene_style::Pattern::Grain => Pattern::Grain,
                scene_style::Pattern::Contours => Pattern::Contours,
                scene_style::Pattern::Scanlines => Pattern::Scanlines,
            },
            panels: match style.panels {
                scene_style::PanelStyle::Glass => Panels::Glass,
                scene_style::PanelStyle::Flat => Panels::Flat,
                scene_style::PanelStyle::Outlined => Panels::Outlined,
            },
            glass: style.glass.round() as u8,
            opacity: Default::default(),
            corners,
            fonts: ThemeFonts { titles: built.fonts.titles.to_owned(), text: built.fonts.text.to_owned(), figures: built.fonts.figures.to_owned() },
        }),
    }
}

fn check_image(image: ImageLook, what: &str) -> Result<(), String> {
    if !DIM.contains(&image.dim) {
        return Err(format!("{what} image dim runs from {} to {}", percent_text(DIM.start()), percent_text(DIM.end())));
    }
    if !BLUR.contains(&image.blur) {
        return Err(format!("{what} image blur runs from {} to {} px", BLUR.start(), BLUR.end()));
    }
    Ok(())
}

fn check_ground(backdrop: &Backdrop, image: ImageLook, what: &str) -> Result<(), String> {
    match backdrop {
        Backdrop::Image(name) if !stored_name(name) => Err(format!("{what} image “{name}” isn’t one BattlePlan stored")),
        _ => check_image(image, what),
    }
}

pub fn check_style(style: &ThemeStyle) -> Result<(), String> {
    check_ground(&style.backdrop, style.image, "the backdrop")?;
    if let Some(main) = &style.main {
        check_ground(&main.backdrop, main.image, "the main view’s backdrop")?;
    }
    if !GLASS.contains(&style.glass) {
        return Err(format!("glass runs from {} to {}", GLASS.start(), GLASS.end()));
    }
    let opacity = style.opacity;
    for (name, value) in [("menu", opacity.menus), ("hover", opacity.hovers), ("popup", opacity.popups), ("dialog", opacity.dialogs)] {
        if !OPACITY.contains(&value) {
            return Err(format!("{name} opacity runs from {} to {}", percent_text(OPACITY.start()), percent_text(OPACITY.end())));
        }
    }
    if !CORNER_SCALE.contains(&style.corners.scale) {
        return Err(format!("the corner scale runs from {} to {}", percent_text(CORNER_SCALE.start()), percent_text(CORNER_SCALE.end())));
    }
    for role in CornerRole::ALL {
        if let Corner::Points(points) = style.corners.get(role)
            && points > CORNER_MAX
        {
            return Err(format!("{} corners run from 0 to {CORNER_MAX} points, or round", role.label()));
        }
    }
    Ok(())
}

pub(crate) fn drawn_style(style: &ThemeStyle) -> scene_style::ThemeStyle {
    let radius = |corner: Corner| match corner {
        Corner::Points(points) => f32::from(points),
        Corner::Round => scene_style::ROUND,
    };
    let radii = CornerRole::ALL.into_iter().fold(Radii { mark: 0.0, chip: 0.0, control: 0.0, panel: 0.0, overlay: 0.0, round: 0.0 }, |mut radii, role| {
        let value = radius(style.corners.get(role));
        match corner_role(role) {
            RadiusRole::Mark => radii.mark = value,
            RadiusRole::Chip => radii.chip = value,
            RadiusRole::Control => radii.control = value,
            RadiusRole::Panel => radii.panel = value,
            RadiusRole::Overlay => radii.overlay = value,
            RadiusRole::Round => radii.round = value,
        }
        radii
    });
    scene_style::ThemeStyle {
        backdrop: match style.backdrop {
            Backdrop::Ambient => scene_style::BackdropStyle::Ambient,
            Backdrop::Solid => scene_style::BackdropStyle::Solid,
            Backdrop::Image(_) => scene_style::BackdropStyle::Image,
            Backdrop::Clear => scene_style::BackdropStyle::Clear,
        },
        pattern: match style.pattern {
            Pattern::None => scene_style::Pattern::None,
            Pattern::Grid => scene_style::Pattern::Grid,
            Pattern::Grain => scene_style::Pattern::Grain,
            Pattern::Contours => scene_style::Pattern::Contours,
            Pattern::Scanlines => scene_style::Pattern::Scanlines,
        },
        panels: match style.panels {
            Panels::Glass => scene_style::PanelStyle::Glass,
            Panels::Flat => scene_style::PanelStyle::Flat,
            Panels::Outlined => scene_style::PanelStyle::Outlined,
        },
        glass: f32::from(style.glass),
        corners: DrawnCorners { scale: f32::from(style.corners.scale), radii },
    }
}

pub fn inputs(half: &ThemeHalf, mode: Mode) -> Result<(ThemeInputs, Overrides), String> {
    let input = |key: &str, text: &str| Srgb8::from_hex(text.trim()).map_err(|_| format!("its {key} is “{text}”, which isn’t a #rrggbb colour"));
    let inputs = ThemeInputs { mode, canvas: input("background", &half.canvas)?, accent: input("accent", &half.accent)?, glow: input("glow", &half.glow)?, contrast: f32::from(half.contrast) };
    let mut overrides = Overrides::default();
    for (name, text) in half.colours.iter().filter(|(name, _)| *name != RETIRED_COLOUR) {
        let role = role_named(name).ok_or_else(|| format!("it names “{name}”, which isn’t a colour BattlePlan draws"))?;
        overrides.colours.push((role, parse_colour(text).map_err(|why| format!("its {name}: {why}"))?));
    }
    for (&slot, text) in &half.series {
        let colour = Srgb8::from_hex(text.trim()).map_err(|_| format!("its chart colour {} is “{text}”, which isn’t a #rrggbb colour", slot + 1))?;
        overrides.series.push((slot, colour));
    }
    Ok((inputs, overrides))
}

pub fn chart_motion(motion: ChartMotion) -> scene_style::ChartMotion {
    match motion {
        ChartMotion::Snappy => scene_style::ChartMotion::Snappy,
        ChartMotion::Smooth => scene_style::ChartMotion::Smooth,
        ChartMotion::Cinematic => scene_style::ChartMotion::Cinematic,
    }
}

pub fn derive(theme: &Theme, mode: Mode, motion: ChartMotion) -> Result<scene_style::Theme, String> {
    let half = theme.half(half(mode)).ok_or_else(|| format!("it has no {} variant", half(mode).word()))?;
    let (inputs, overrides) = inputs(half, mode)?;
    let derived = if overrides.is_empty() && inputs == ThemeInputs::reference(mode) {
        scene_style::Theme::built_in(mode).clone()
    } else {
        scene_style::Theme::overridden(inputs, &overrides).map_err(|error| error.to_string())?
    };
    Ok(derived.with_appearance(&scene_style::Appearance {
        opacity: FloatingSurface::ALL.map(|kind| theme.style.opacity.get(kind)),
        ..scene_style::Appearance::of(&drawn_style(&theme.style), chart_motion(motion))
    }))
}

pub fn chosen(settings: &Settings) -> Theme {
    let id = &settings.appearance.theme;
    settings.themes.iter().find(|theme| &theme.id == id).cloned().or_else(|| built_in(id).map(built_in_theme)).unwrap_or_else(|| built_in_theme(reference()))
}

pub fn shown_mode(settings: &Settings, wanted: Mode) -> Mode {
    mode(chosen(settings).shown(half(wanted)))
}

pub fn ground(theme: &Theme) -> Ground {
    Ground { backdrop: theme.style.backdrop.clone(), image: theme.style.image }
}

pub fn main_ground(theme: &Theme) -> Ground {
    theme.style.main.clone().unwrap_or_else(|| ground(theme))
}

pub fn fallback(mode: Mode, motion: ChartMotion) -> scene_style::Theme {
    let reference = reference();
    scene_style::Theme::built_in(mode).with_appearance(&scene_style::Appearance::of(&reference.style, chart_motion(motion)))
}

pub fn resolve(settings: &Settings, mode: Mode) -> Result<scene_style::Theme, String> {
    let theme = chosen(settings);
    derive(&theme, mode, settings.appearance.chart_motion).map_err(|why| format!("The theme “{}” can’t be drawn in {} mode: {why}", theme.name, if mode == Mode::Dark { "dark" } else { "light" }))
}

pub fn fonts(theme: &Theme) -> [Option<String>; 3] {
    let own = |family: &str| (!family.trim().is_empty() && family.trim() != BUNDLED_FONT).then(|| family.trim().to_owned());
    [own(&theme.style.fonts.titles), own(&theme.style.fonts.text), own(&theme.style.fonts.figures)]
}
