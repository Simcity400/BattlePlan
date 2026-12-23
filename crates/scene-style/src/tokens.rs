use crate::appearance::Appearance;
use crate::colour::{Colour, Srgb8};
use crate::gate::MarkGround;
use crate::generated::{
    BACKDROP_BAKE_BLUR, BACKDROP_CANVAS, BACKDROP_LIGHTS, Blurs, ColourRole, ColourRoles, Elevations, FOLLOWERS,
    FocusRing, Followers, GATE, GLASS_LEGIBLE, GLASS_SATURATION, GlassSurface, Grid, LENS, MOTIONS, Motions, Radii, Space,
    Strokes, TYPE_MIN_SIZE, TypeScale, glass_finish,
};
use crate::library::BackdropStyle;
use crate::glass::{Backdrop, FloatingSurface, GlassRecipe, GlassTier, LiquidGlass, Material, legible_window};
use crate::palette::{Palette, Ramp, RampKind};
use crate::scale::Scale;
use crate::theme::{Mode, ModeDesign, Theme};
use crate::type_scale::{TypeStyle, Typography};

pub const PROBE: Srgb8 = Srgb8::new(0x01, 0xfe, 0xa7);
pub(crate) const PROBE_ALTERNATE: Srgb8 = Srgb8::new(0xfe, 0x01, 0xa7);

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
    pub typography: Typography,
    pub diagnostics: TypeStyle,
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
    pub materials: [Material; GlassSurface::COUNT],
    pub floating_materials: [Material; FloatingSurface::ALL.len()],
    pub lens: LiquidGlass,
    pub marks: MarkGround,
    pub partner: Partner,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Partner {
    pub series: Palette,
    pub marks: MarkGround,
}

struct Sizes {
    stroke: Strokes,
    radius: Radii,
    design_blur: Blurs,
    blur: Blurs,
    elevation: Elevations,
    lens: LiquidGlass,
}

impl Sizes {
    fn at(scale: Scale, mode: Mode, appearance: &Appearance, colour: &ColourRoles) -> Self {
        let design_blur = Blurs::at(scale);
        let elevation = Elevations::at(mode, scale, colour);
        let lens = LiquidGlass::resolve(crate::live::get().map_or(&LENS, |live| &live.lens), mode, scale, colour, &elevation);
        Self { stroke: Strokes::at(scale), radius: appearance.radii(scale), design_blur, blur: appearance.blurs(design_blur), elevation, lens }
    }
}

impl Partner {
    fn of(mode: Mode, appearance: &Appearance) -> Self {
        let theme = Theme::built_in(mode.other());
        let colour = appearance.panels.applied(theme.colour());
        Self { series: theme.series().saturated(appearance.saturation), marks: MarkGround::on(ModeDesign::live(theme.mode()).gate, theme.mode(), |role| colour.get(role)) }
    }
}

impl Tokens {
    pub fn number_transition(&self) -> Option<crate::Motion> {
        self.appearance.smooth_numbers.then_some(self.motion.digit)
    }

    pub fn resolve(theme: &Theme, scale: Scale) -> Self {
        let appearance = *theme.appearance();
        let colour = appearance.panels.applied(theme.colour());
        let Sizes { stroke, radius, design_blur, blur, elevation, lens } = Sizes::at(scale, theme.mode(), &appearance, &colour);
        let inks = GLASS_LEGIBLE.map(|role| colour.get(role));
        let finish = glass_finish();
        let live = crate::live::get();
        let materials = GlassSurface::ALL.map(|surface| {
            let spec = surface.spec();
            let tint = colour.get(spec.tint);
            let (window, legible) = legible_window(tint, &inks, GATE.text);
            Material {
                surface,
                solid: spec.solid,
                tint,
                flat_tint: colour.get(spec.flat_tint),
                blur: blur.get(spec.blur),
                saturation: spec.saturation[usize::from(theme.mode() == Mode::Light)],
                window,
                legible,
                rim: spec.rim,
                grain: finish.grain,
                highlight: colour.get(finish.highlight),
                edge: colour.get(finish.edge),
                edge_width: stroke.get(finish.edge_width),
                radius: radius.get(spec.radius),
                shadow: elevation.get(spec.elevation),
            }
        });
        let floating_materials = FloatingSurface::ALL.map(|kind| {
            let surface = kind.surface();
            let base = materials[surface as usize];
            let alpha = f32::from(appearance.opacity[kind as usize]) / 100.0;
            let tint = base.tint.with_alpha(alpha);
            let (window, legible) = legible_window(tint, &inks, GATE.text);
            if !legible {
                return base;
            }
            let flat = theme.tints()[surface as usize][1];
            Material {
                tint,
                flat_tint: base.flat_tint.with_alpha(flat.max(alpha)),
                blur: if alpha == 1.0 { 0.0 } else { design_blur.get(surface.spec().blur) },
                window,
                legible,
                ..base
            }
        });
        Self {
            mode: theme.mode(),
            scale,
            colour,
            series: theme.series().saturated(appearance.saturation),
            sequential: theme.sequential().saturated(appearance.saturation),
            diverging: theme.diverging().saturated(appearance.saturation),
            type_scale: Typography::default().apply(&TypeScale::at(scale)),
            type_min_size: scale.px(type_min_size()),
            typography: Typography::default(),
            diagnostics: Typography::default().diagnostics(&TypeScale::at(scale)),
            space: Space::at(scale),
            grid: Grid::at(scale),
            focus_ring: FocusRing::at(scale, &stroke, &radius),
            radius,
            stroke,
            blur,
            elevation,
            glass_saturation: GLASS_SATURATION,
            motion: appearance.motions(crate::live::get().map_or(MOTIONS, |live| live.motions)),
            followers: appearance.followers(live.map_or(FOLLOWERS, |live| live.followers)),
            appearance,
            materials,
            floating_materials,
            lens,
            marks: MarkGround::on(ModeDesign::live(theme.mode()).gate, theme.mode(), |role| colour.get(role)),
            partner: Partner::of(theme.mode(), &appearance),
        }
    }

    pub fn rescaled(&self, scale: Scale) -> Self {
        let Sizes { stroke, radius, design_blur, blur, elevation, lens } = Sizes::at(scale, self.mode, &self.appearance, &self.colour);
        let materials = self.materials.map(|held| {
            let spec = held.surface.spec();
            Material { blur: blur.get(spec.blur), edge_width: stroke.get(glass_finish().edge_width), radius: radius.get(spec.radius), shadow: elevation.get(spec.elevation), ..held }
        });
        let floating_materials = FloatingSurface::ALL.map(|kind| {
            let (surface, held) = (kind.surface(), self.floating_materials[kind as usize]);
            let base = materials[surface as usize];
            let alpha = f32::from(self.appearance.opacity[kind as usize]) / 100.0;
            if !held.legible || held.tint != base.tint.with_alpha(alpha) {
                return base;
            }
            let blur = if alpha == 1.0 { 0.0 } else { design_blur.get(surface.spec().blur) };
            Material { tint: held.tint, flat_tint: held.flat_tint, blur, window: held.window, legible: held.legible, ..base }
        });
        Self { scale, space: Space::at(scale), grid: Grid::at(scale), focus_ring: FocusRing::at(scale, &stroke, &radius), radius, stroke, blur, elevation, materials, floating_materials, lens, ..self.clone() }.typed(self.typography)
    }

    pub fn typed(self, typography: Typography) -> Self {
        let base = TypeScale::at(self.scale);
        Self {
            type_scale: typography.apply(&base),
            type_min_size: self.scale.px(type_min_size()) * typography.interface,
            typography,
            diagnostics: typography.diagnostics(&base),
            ..self
        }
    }

    pub fn probing(&self, roles: &[ColourRole], series: &[usize]) -> Tokens {
        let mut out = self.clone();
        let sentinel = |held: Colour| Colour { srgb: if held.srgb == PROBE { PROBE_ALTERNATE } else { PROBE }, ..held };
        for &role in roles {
            let held = out.colour.get_mut(role);
            *held = sentinel(*held);
        }
        for &slot in series {
            if let Some(held) = out.series.slot(slot) {
                out.series.set_slot(slot, sentinel(held));
            }
        }
        out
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
        let finish = glass_finish();
        let (tint, blur, saturation) = match tier {
            GlassTier::Full | GlassTier::Lite => (self.colour(spec.tint), self.blur.get(spec.blur), self.glass_saturation),
            GlassTier::Flat => (self.colour(spec.flat_tint), 0.0, 1.0),
            GlassTier::Solid => (self.colour(spec.flat_tint).with_alpha(1.0), 0.0, 1.0),
        };
        GlassRecipe {
            tier,
            tint,
            blur,
            saturation,
            highlight: self.colour(finish.highlight),
            edge: self.colour(finish.edge),
            edge_width: self.stroke.get(finish.edge_width),
            radius: self.radius.get(spec.radius),
            shadow: self.elevation.get(spec.elevation),
        }
    }

    pub fn material(&self, surface: GlassSurface) -> Material {
        self.materials[surface as usize]
    }

    pub fn floating_material(&self, kind: FloatingSurface) -> Material {
        self.floating_materials[kind as usize]
    }

    pub fn backdrop(&self) -> Backdrop {
        self.backdrop_lit(self.appearance.backdrop == BackdropStyle::Ambient)
    }

    pub fn backdrop_lit(&self, lit: bool) -> Backdrop {
        Backdrop {
            canvas: self.colour(BACKDROP_CANVAS),
            lights: BACKDROP_LIGHTS.map(|role| if lit { self.colour(role) } else { self.colour(role).with_alpha(0.0) }),
            bake_blur: self.blur.get(BACKDROP_BAKE_BLUR),
            pattern: self.appearance.pattern,
            pattern_ink: self.colour(ColourRole::BackdropPattern),
            scale: self.scale.px(1.0),
        }
    }
}

impl Tokens {
    pub fn styles(&self) -> crate::generated::FamilyStyles {
        let design = Appearance::reference().radii(self.scale);
        crate::generated::FamilyStyles::at(self.scale).cornered(|role| {
            let at = design.get(role);
            if at > 0.0 { self.radius.get(role) / at } else { 1.0 }
        })
    }
}

fn type_min_size() -> f32 {
    crate::live::get().map_or(TYPE_MIN_SIZE, |live| live.type_min_size)
}
