use crate::colour::{Colour, LUMA, Rgb, decode, encode, packed_alpha};
use crate::generated::{BACKDROP_LIGHTS, GlassSurface, SHADOW_LAYERS};
use crate::scale::Scale;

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLayer {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub colour: Colour,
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
    if top { ls.fold(f64::NEG_INFINITY, f64::max) } else { ls.fold(f64::INFINITY, f64::min) }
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
