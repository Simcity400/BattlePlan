use crate::colour::{Colour, Srgb8};
use crate::generated::{BUILT_IN_THEMES, CORNERS_SETTING, ColourRole, ColourRoles, ROUND, Radii, RadiusRole};
use crate::scale::Scale;
use crate::theme::{Mode, ThemeInputs};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeKind {
    BuiltIn,
    Palette,
    Signature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BackdropStyle {
    Ambient,
    Solid,
    Image,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pattern {
    None,
    Grid,
    Grain,
    Contours,
    Scanlines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelStyle {
    Glass,
    Flat,
    Outlined,
}

impl PanelStyle {
    pub(crate) fn applied(self, colours: &ColourRoles) -> ColourRoles {
        let mut out = ColourRole::ALL.map(|role| colours.get(role));
        let mut set = |role: ColourRole, colour: Colour| out[role as usize] = colour;
        match self {
            PanelStyle::Glass => {}
            PanelStyle::Flat => {
                set(ColourRole::GlassPanel, colours.get(ColourRole::GlassPanelFlat));
                set(ColourRole::PanelRimTop, colours.get(ColourRole::PanelRimTop).with_alpha(0.0));
            }
            PanelStyle::Outlined => {
                set(ColourRole::GlassPanel, colours.get(ColourRole::GlassPanelFlat));
                set(ColourRole::PanelRimTop, colours.get(ColourRole::PanelRimTop).with_alpha(0.0));
                set(ColourRole::PanelRim, colours.get(ColourRole::PanelOutline));
                set(ColourRole::GlassEdge, colours.get(ColourRole::PanelOutline));
            }
        }
        ColourRoles::from_array(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners {
    pub scale: f32,
    pub radii: Radii,
}

impl Corners {
    pub const SCALE: std::ops::RangeInclusive<f32> = CORNERS_SETTING.min..=CORNERS_SETTING.max;
    pub const ROLE_MAX: f32 = CORNERS_SETTING.role_max;

    pub fn round(radius: f32) -> bool {
        radius > CORNERS_SETTING.role_max
    }

    pub fn within(self) -> Self {
        let scale = if self.scale.is_nan() { CORNERS_SETTING.reference } else { self.scale.clamp(CORNERS_SETTING.min, CORNERS_SETTING.max) };
        let radii = self.radii.map(|_, r| if Self::round(r) { ROUND } else if r.is_nan() { 0.0 } else { r.max(0.0) });
        Self { scale, radii }
    }

    pub fn drawn(&self, role: RadiusRole) -> f32 {
        let r = self.radii.get(role);
        if Self::round(r) { ROUND } else { r * self.scale / CORNERS_SETTING.reference }
    }

    pub(crate) fn at(&self, scale: Scale) -> Radii {
        self.radii.map(|role, _| scale.px(self.drawn(role)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeStyle {
    pub backdrop: BackdropStyle,
    pub pattern: Pattern,
    pub panels: PanelStyle,
    pub glass: f32,
    pub corners: Corners,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeFonts<'a> {
    pub titles: &'a str,
    pub text: &'a str,
    pub figures: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeHalf {
    pub inputs: ThemeInputs,
    pub colours: &'static [(ColourRole, Colour)],
    pub series: &'static [Srgb8],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuiltInTheme {
    pub id: &'static str,
    pub name: &'static str,
    pub mood: &'static str,
    pub kind: ThemeKind,
    pub halves: [ThemeHalf; 2],
    pub style: ThemeStyle,
    pub fonts: ThemeFonts<'static>,
}

impl BuiltInTheme {
    pub fn all() -> &'static [BuiltInTheme] {
        crate::live::get().map_or(&BUILT_IN_THEMES, |live| live.themes)
    }

    pub fn reference() -> &'static BuiltInTheme {
        &Self::all()[0]
    }

    pub fn find(id: &str) -> Option<&'static BuiltInTheme> {
        Self::all().iter().find(|theme| theme.id == id)
    }

    pub fn half(&self, mode: Mode) -> &ThemeHalf {
        &self.halves[mode.index()]
    }

    pub fn overrides(&self, mode: Mode) -> Overrides {
        let half = self.half(mode);
        Overrides { colours: half.colours.to_vec(), series: half.series.iter().copied().enumerate().collect() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overrides {
    pub colours: Vec<(ColourRole, Colour)>,
    pub series: Vec<(usize, Srgb8)>,
}

impl Overrides {
    pub fn is_empty(&self) -> bool {
        self.colours.is_empty() && self.series.is_empty()
    }

    pub(crate) fn colour(&self, role: ColourRole) -> Option<Colour> {
        self.colours.iter().rev().find(|(at, _)| *at == role).map(|&(_, colour)| colour)
    }
}
