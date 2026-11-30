use crate::appearance::{Appearance, CountryColours};
use crate::colour::{Colour, Srgb8};
use crate::gate::{Panel, PanelSurfaces};
use crate::generated::{
    BACKDROP_BAKE_BLUR, BACKDROP_CANVAS, BACKDROP_LIGHTS, Blurs, ColourRole, ColourRoles, Elevations, FOLLOWERS, GATE,
    FocusRing, Followers, GLASS_EDGE, GLASS_EDGE_WIDTH, GLASS_HIGHLIGHT, GLASS_SATURATION, GlassSurface,
    Grid, MOTIONS, Motions, Radii, Space, Strokes, TYPE_MIN_SIZE, TypeScale,
};
use crate::glass::{Backdrop, GlassRecipe, GlassTier};
use crate::palette::{Palette, Ramp, RampKind};
use crate::scale::Scale;
use crate::theme::{Mode, Theme, solve_lightness};

#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    pub mode: Mode,
    pub scale: Scale,
    pub colour: ColourRoles,
    pub series: Palette,
    pub sequential: Ramp,
    pub diverging: Ramp,
    pub type_scale: TypeScale,
    pub type_min_size: f32,
    pub space: Space,
    pub grid: Grid,
    pub radius: Radii,
    pub stroke: Strokes,
    pub blur: Blurs,
    pub focus_ring: FocusRing,
    pub elevation: Elevations,
    pub glass_saturation: f32,
    pub motion: Motions,
    pub followers: Followers,
    pub appearance: Appearance,
}

impl Tokens {
    pub fn resolve(theme: &Theme, scale: Scale) -> Self {
        let appearance = *theme.appearance();
        let stroke = Strokes::at(scale);
        let radius = appearance.radii(Radii::at(scale));
        Self {
            mode: theme.mode(),
            scale,
            colour: *theme.colour(),
            series: theme.series().clone(),
            sequential: theme.sequential().clone(),
            diverging: theme.diverging().clone(),
            type_scale: TypeScale::at(scale),
            type_min_size: scale.px(TYPE_MIN_SIZE),
            space: Space::at(scale),
            grid: Grid::at(scale),
            focus_ring: FocusRing::at(scale, &stroke, &radius),
            radius,
            stroke,
            blur: appearance.blurs(Blurs::at(scale)),
            elevation: Elevations::at(theme.mode(), scale),
            glass_saturation: GLASS_SATURATION,
            motion: appearance.motions(MOTIONS),
            followers: appearance.followers(FOLLOWERS),
            appearance,
        }
    }

    pub fn colour(&self, role: ColourRole) -> Colour {
        self.colour.get(role)
    }

    pub fn ramp(&self, kind: RampKind) -> &Ramp {
        match kind {
            RampKind::Sequential => &self.sequential,
            RampKind::Diverging => &self.diverging,
        }
    }

    pub fn glass(&self, tier: GlassTier, surface: GlassSurface) -> GlassRecipe {
        let spec = surface.spec();
        let (tint, blur, saturation) = match tier {
            GlassTier::Full => (spec.tint, self.blur.get(spec.blur), self.glass_saturation),
            GlassTier::Flat => (spec.flat_tint, 0.0, 1.0),
        };
        GlassRecipe {
            tier,
            tint: self.colour(tint),
            blur,
            saturation,
            highlight: self.colour(GLASS_HIGHLIGHT),
            edge: self.colour(GLASS_EDGE),
            edge_width: self.stroke.get(GLASS_EDGE_WIDTH),
            radius: self.radius.get(spec.radius),
            shadow: self.elevation.get(spec.elevation),
        }
    }

    pub fn country_colour(&self, recorded: Srgb8) -> Colour {
        let raw = Colour::opaque(recorded);
        if self.appearance.country_colours == CountryColours::Raw {
            return raw;
        }
        let gated = self.series.slot(0).unwrap_or(raw);
        let Ok(surfaces) = PanelSurfaces::over(&Panel::of(&GATE, |role| self.colour(role))) else { return gated };
        solve_lightness(recorded, 1.0, surfaces.all(), GATE.marks, self.mode == Mode::Dark).map_or(gated, Colour::opaque)
    }

    pub fn backdrop(&self) -> Backdrop {
        Backdrop {
            canvas: self.colour(BACKDROP_CANVAS),
            lights: BACKDROP_LIGHTS.map(|role| self.colour(role)),
            bake_blur: self.blur.get(BACKDROP_BAKE_BLUR),
        }
    }
}
