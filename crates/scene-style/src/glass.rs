use crate::colour::{Colour, LUMA, Rgb, Srgb8, decode, encode, packed_alpha};
use crate::generated::{BACKDROP_LIGHTS, ColourRole, ColourRoles, ElevationRole, Elevations, GlassSurface, LensFaceRole, SHADOW_LAYERS};
use crate::scale::Scale;
use crate::theme::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlassTier {
    Full,
    Flat,
    Lite,
    Solid,
}

impl GlassTier {
    pub fn blurs(self) -> bool {
        matches!(self, GlassTier::Full | GlassTier::Lite)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatingSurface {
    Menu,
    Hover,
    Popup,
    Dialog,
}

impl FloatingSurface {
    pub const ALL: [Self; 4] = [Self::Menu, Self::Hover, Self::Popup, Self::Dialog];

    pub(crate) fn surface(self) -> GlassSurface {
        match self {
            Self::Menu | Self::Hover | Self::Popup => GlassSurface::Overlay,
            Self::Dialog => GlassSurface::Window,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLayer {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub colour: Colour,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ShadowInk {
    Literal(Colour),
    Role { role: ColourRole, alpha: Option<f32> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShadowSpec {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub ink: ShadowInk,
}

impl ShadowSpec {
    pub(crate) fn at(self, scale: Scale, colour: &ColourRoles) -> ShadowLayer {
        let ink = match self.ink {
            ShadowInk::Literal(ink) => ink,
            ShadowInk::Role { role, alpha: None } => colour.get(role),
            ShadowInk::Role { role, alpha: Some(alpha) } => colour.get(role).with_alpha(alpha),
        };
        ShadowLayer::new(self.x, self.y, self.blur, self.spread, ink, scale)
    }
}

impl ShadowLayer {
    pub(crate) fn new(x: f32, y: f32, blur: f32, spread: f32, colour: Colour, scale: Scale) -> Self {
        Self { x: scale.px(x), y: scale.px(y), blur: scale.px(blur), spread: scale.px(spread), colour }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassRecipe {
    pub tier: GlassTier,
    pub tint: Colour,
    pub blur: f32,
    pub saturation: f32,
    pub highlight: Colour,
    pub edge: Colour,
    pub edge_width: f32,
    pub radius: f32,
    pub shadow: [ShadowLayer; SHADOW_LAYERS],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop {
    pub canvas: Colour,
    pub lights: [Colour; BACKDROP_LIGHTS.len()],
    pub bake_blur: f32,
    pub pattern: crate::library::Pattern,
    pub pattern_ink: Colour,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub surface: GlassSurface,
    pub solid: bool,
    pub tint: Colour,
    pub flat_tint: Colour,
    pub blur: f32,
    pub saturation: f32,
    pub window: [f32; 2],
    pub legible: bool,
    pub rim: f32,
    pub grain: f32,
    pub highlight: Colour,
    pub edge: Colour,
    pub edge_width: f32,
    pub radius: f32,
    pub shadow: [ShadowLayer; SHADOW_LAYERS],
}

impl Material {
    pub fn inner_radius(&self, inset: f32) -> f32 {
        (self.radius - inset).max(0.0)
    }

    pub fn composite(&self, backdrop: [f64; 3]) -> [f64; 3] {
        let held = held_in(saturated(backdrop, f64::from(self.saturation)), self.window.map(f64::from));
        tinted(held, self.tint)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    pub centre: [f32; 2],
    pub radii: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensSpecular {
    pub offset: f32,
    pub spread: f32,
    pub blur: f32,
    pub ring: f32,
    pub glow: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bevel {
    pub fraction: f32,
    pub min: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refraction {
    pub fraction: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frost {
    pub blur: f32,
    pub saturation: f32,
    pub brightness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensFace {
    pub fill: Colour,
    pub fill_edge: Colour,
    pub lit: Colour,
    pub shade: Colour,
    pub ring: Colour,
    pub glow: Colour,
    pub sheen: Colour,
    pub ink: Colour,
    pub shadow: [ShadowLayer; SHADOW_LAYERS],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensHover {
    pub glow: Colour,
    pub lift: f32,
    pub shadow: [ShadowLayer; SHADOW_LAYERS],
    pub press_scale: f32,
    pub press_lift: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Veil {
    pub fill: Colour,
    pub frost: Frost,
    pub fade: f32,
    pub reach: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidGlass {
    pub fill: Ellipse,
    pub fill_stops: [f32; 2],
    pub sheen: Ellipse,
    pub sheen_reach: f32,
    pub specular: LensSpecular,
    pub bevel: Bevel,
    pub refraction: Refraction,
    pub frost: Frost,
    pub faces: [LensFace; LensFaceRole::COUNT],
    pub hover: LensHover,
    pub veil: Veil,
    pub flat: Colour,
}

impl LiquidGlass {
    pub fn face(&self, role: LensFaceRole) -> &LensFace {
        &self.faces[role as usize]
    }

    pub fn fill_at(&self, role: LensFaceRole, uv: [f32; 2]) -> Colour {
        let face = self.face(role);
        let (e, [s0, s1]) = (self.fill, self.fill_stops);
        let t = ((uv[0] - e.centre[0]) / e.radii[0]).hypot((uv[1] - e.centre[1]) / e.radii[1]);
        let k = f64::from(((t - s0) / (s1 - s0).max(1e-3)).clamp(0.0, 1.0));
        let premultiplied = |c: Colour| {
            let a = packed_alpha(c.alpha);
            (c.srgb.encoded().map(|v| v * a), a)
        };
        let ((inner, ai), (outer, ao)) = (premultiplied(face.fill), premultiplied(face.fill_edge));
        let alpha = ai + (ao - ai) * k;
        if alpha <= 0.0 {
            return Colour::new(face.fill.srgb, 0.0);
        }
        let [r, g, b] = [0, 1, 2].map(|i| ((inner[i] + (outer[i] - inner[i]) * k) / alpha * 255.0).round().clamp(0.0, 255.0) as u8);
        Colour::new(Srgb8::new(r, g, b), alpha as f32)
    }

    pub(crate) fn resolve(design: &LensDesign, mode: Mode, scale: Scale, colour: &ColourRoles, elevation: &Elevations) -> Self {
        let m = usize::from(mode == Mode::Light);
        let layer = |role: Option<ColourRole>| role.map_or(Colour::new(Srgb8::default(), 0.0), |r| colour.get(r));
        let frost = |blur: f32, saturation: f32, brightness: f32| Frost { blur: scale.px(blur), saturation, brightness };
        let s = design.specular;
        let faces = design.faces.map(|f| {
            let filled = |role: ColourRole| {
                let c = colour.get(role);
                c.with_alpha(c.alpha * f.opacity)
            };
            LensFace {
                fill: filled(f.fill),
                fill_edge: filled(f.fill_edge),
                lit: layer(f.lit),
                shade: layer(f.shade),
                ring: layer(f.ring),
                glow: layer(f.glow),
                sheen: layer(f.sheen),
                ink: colour.get(f.ink),
                shadow: elevation.get(f.shadow),
            }
        });
        let h = design.hover;
        let v = design.veil;
        Self {
            fill: design.fill,
            fill_stops: design.fill_stops,
            sheen: design.sheen,
            sheen_reach: design.sheen_reach,
            specular: LensSpecular { offset: scale.px(s.offset), spread: scale.px(s.spread), blur: scale.px(s.blur), ring: scale.px(s.ring), glow: scale.px(s.glow) },
            bevel: Bevel { fraction: design.bevel.fraction, min: scale.px(design.bevel.min) },
            refraction: Refraction { fraction: design.refraction.fraction, min: scale.px(design.refraction.min), max: scale.px(design.refraction.max) },
            frost: frost(design.frost.blur, design.frost.saturation[m], design.frost.brightness[m]),
            faces,
            hover: LensHover { glow: colour.get(h.glow), lift: h.lift[m], shadow: elevation.get(h.shadow), press_scale: h.press_scale, press_lift: h.press_lift },
            veil: Veil { fill: colour.get(v.fill), frost: frost(v.blur, v.saturation, v.brightness), fade: v.fade, reach: scale.px(v.reach) },
            flat: colour.get(design.flat),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrostDesign {
    pub blur: f32,
    pub saturation: [f32; 2],
    pub brightness: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FaceDesign {
    pub fill: ColourRole,
    pub fill_edge: ColourRole,
    pub opacity: f32,
    pub lit: Option<ColourRole>,
    pub shade: Option<ColourRole>,
    pub ring: Option<ColourRole>,
    pub glow: Option<ColourRole>,
    pub sheen: Option<ColourRole>,
    pub ink: ColourRole,
    pub shadow: ElevationRole,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HoverDesign {
    pub glow: ColourRole,
    pub lift: [f32; 2],
    pub shadow: ElevationRole,
    pub press_scale: f32,
    pub press_lift: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VeilDesign {
    pub fill: ColourRole,
    pub blur: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub fade: f32,
    pub reach: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LensDesign {
    pub fill: Ellipse,
    pub fill_stops: [f32; 2],
    pub sheen: Ellipse,
    pub sheen_reach: f32,
    pub specular: LensSpecular,
    pub bevel: Bevel,
    pub refraction: Refraction,
    pub frost: FrostDesign,
    pub faces: [FaceDesign; LensFaceRole::COUNT],
    pub hover: HoverDesign,
    pub veil: VeilDesign,
    pub flat: ColourRole,
}

pub(crate) const WINDOW_STEPS: f32 = 255.0;
const LEGIBLE_MARGIN: f64 = 1.03;
const FACE_SAMPLES: usize = 9;
const BISECTIONS: usize = 18;

pub(crate) fn saturated(rgb: Rgb, amount: f64) -> Rgb {
    let luma = LUMA[0] * rgb[0] + LUMA[1] * rgb[1] + LUMA[2] * rgb[2];
    rgb.map(|v| (luma + (v - luma) * amount).clamp(0.0, 1.0))
}

pub(crate) fn held_in(rgb: Rgb, [lo, hi]: [f64; 2]) -> Rgb {
    let lin = rgb.map(decode);
    let y = LUMA[0] * lin[0] + LUMA[1] * lin[1] + LUMA[2] * lin[2];
    let lin = if y > hi && y > 0.0 {
        lin.map(|v| v * hi / y)
    } else if y < lo && y < 1.0 {
        let t = (lo - y) / (1.0 - y);
        lin.map(|v| v + (1.0 - v) * t)
    } else {
        lin
    };
    lin.map(encode)
}

pub(crate) fn tinted(rgb: Rgb, tint: Colour) -> Rgb {
    let a = packed_alpha(tint.alpha);
    let t = tint.srgb.encoded();
    [0, 1, 2].map(|i| t[i] * a + rgb[i] * (1.0 - a))
}

fn luminance(rgb: Rgb) -> f64 {
    let lin = rgb.map(decode);
    LUMA[0] * lin[0] + LUMA[1] * lin[1] + LUMA[2] * lin[2]
}

fn faces() -> Vec<Rgb> {
    let n = FACE_SAMPLES;
    let at = |k: usize| k as f64 / (n - 1) as f64;
    let mut out = Vec::with_capacity(6 * n * n);
    for axis in 0..3 {
        for side in [0.0, 1.0] {
            for i in 0..n {
                for j in 0..n {
                    let mut c = [0.0; 3];
                    c[axis] = side;
                    c[(axis + 1) % 3] = at(i);
                    c[(axis + 2) % 3] = at(j);
                    out.push(c);
                }
            }
        }
    }
    out
}

fn bounds(tint: Colour, inks: &[Colour], target: f64) -> (f64, f64) {
    let ground = luminance(tint.srgb.encoded());
    let (mut brightest, mut darkest) = (f64::INFINITY, f64::NEG_INFINITY);
    for ink in inks {
        let l = luminance(ink.srgb.encoded());
        if l > ground {
            brightest = brightest.min((l + 0.05) / target - 0.05);
        } else {
            darkest = darkest.max(target * (l + 0.05) - 0.05);
        }
    }
    (brightest, darkest)
}

fn extreme(samples: &[Rgb], tint: Colour, window: [f64; 2], top: bool) -> f64 {
    let ls = samples.iter().map(|&c| luminance(tinted(held_in(c, window), tint)));
    if top {
        return ls.fold(f64::NEG_INFINITY, f64::max);
    }
    let mut darkest = ls.fold(f64::INFINITY, f64::min);
    let floor = window[0];
    if floor > 0.0 {
        // The darkest tinted colour can lie between samples, where the luminance
        // floor cuts an edge of the linear RGB cube. Check those intersections.
        for channel in 0..3 {
            let (a, b) = ((channel + 1) % 3, (channel + 2) % 3);
            for x in [0.0, 1.0] {
                for y in [0.0, 1.0] {
                    let value = (floor - x * LUMA[a] - y * LUMA[b]) / LUMA[channel];
                    if (0.0..=1.0).contains(&value) {
                        let mut rgb = [0.0; 3];
                        rgb[a] = x;
                        rgb[b] = y;
                        rgb[channel] = encode(value);
                        darkest = darkest.min(luminance(tinted(rgb, tint)));
                    }
                }
            }
        }
    }
    darkest
}

fn solve(samples: &[Rgb], tint: Colour, (brightest, darkest): (f64, f64)) -> Option<[f64; 2]> {
    let mut hi = 1.0f64;
    if extreme(samples, tint, [0.0, 1.0], true) > brightest {
        if extreme(samples, tint, [0.0, 0.0], true) > brightest {
            return None;
        }
        let (mut ok, mut bad) = (0.0f64, 1.0f64);
        for _ in 0..BISECTIONS {
            let mid = 0.5 * (ok + bad);
            if extreme(samples, tint, [0.0, mid], true) <= brightest { ok = mid } else { bad = mid }
        }
        hi = ok;
    }
    let mut lo = 0.0f64;
    if extreme(samples, tint, [0.0, hi], false) < darkest {
        if extreme(samples, tint, [hi, hi], false) < darkest {
            return None;
        }
        let (mut bad, mut ok) = (0.0f64, hi);
        for _ in 0..BISECTIONS {
            let mid = 0.5 * (ok + bad);
            if extreme(samples, tint, [mid, hi], false) >= darkest { ok = mid } else { bad = mid }
        }
        lo = ok;
    }
    let steps = f64::from(WINDOW_STEPS);
    Some([(lo * steps).ceil() / steps, (hi * steps).floor() / steps])
}

pub(crate) fn legible_window(tint: Colour, inks: &[Colour], ratio: f64) -> ([f32; 2], bool) {
    let samples = faces();
    let exact = bounds(tint, inks, ratio);
    let found = solve(&samples, tint, bounds(tint, inks, ratio * LEGIBLE_MARGIN)).or_else(|| solve(&samples, tint, exact));
    match found {
        Some(window) => {
            let legible = window[0] <= window[1] && extreme(&samples, tint, window, true) <= exact.0 && extreme(&samples, tint, window, false) >= exact.1;
            (window.map(|v| v as f32), legible)
        }
        None => ([0.0, 1.0], false),
    }
}
