use crate::colour::{self, Colour, Rgb, Srgb8, decode, encode, quantise, ratio_encoded};
use crate::generated::{
    BACKDROP_CANVAS, BACKDROP_LIGHTS, ColourRole, ColourRoles, GATE, GLASS_BLEND, GLASS_PANEL, GLASS_SATURATION,
};
use crate::glass::Blend;
use crate::palette::{Palette, Vision};
use crate::theme::{Mode, ThemeError};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct PanelSurfaces {
    pub calm: Rgb,
    pub lit: Rgb,
    pub calm_saturated: Rgb,
    pub lit_saturated: Rgb,
    pub flat: Rgb,
}

impl PanelSurfaces {
    pub fn of(get: impl Fn(ColourRole) -> Colour) -> Self {
        let spec = GLASS_PANEL.spec();
        let layer = |c: Colour, bottom: Rgb| compose(c.srgb.encoded(), f64::from(c.alpha), bottom);
        let canvas = get(BACKDROP_CANVAS).srgb.encoded();
        let lit = BACKDROP_LIGHTS.iter().fold(canvas, |acc, &role| layer(get(role), acc));
        let tint = get(spec.tint);
        Self {
            calm: layer(tint, canvas),
            lit: layer(tint, lit),
            calm_saturated: layer(tint, saturated(canvas)),
            lit_saturated: layer(tint, saturated(lit)),
            flat: layer(get(spec.flat_tint), canvas),
        }
    }

    pub fn all(&self) -> [Rgb; 5] {
        [self.calm, self.lit, self.calm_saturated, self.lit_saturated, self.flat]
    }

    fn unsaturated(&self) -> [Rgb; 3] {
        [self.calm, self.lit, self.flat]
    }
}

fn compose(top: Rgb, alpha: f64, bottom: Rgb) -> Rgb {
    match GLASS_BLEND {
        Blend::Srgb => colour::over_encoded(top, alpha, bottom),
        Blend::Linear => colour::over_linear(top, alpha, bottom),
    }
}

fn saturated(rgb: Rgb) -> Rgb {
    let amount = f64::from(GLASS_SATURATION);
    match GLASS_BLEND {
        Blend::Srgb => colour::saturate(rgb, amount),
        Blend::Linear => colour::saturate(rgb.map(decode), amount).map(encode),
    }
}

fn worst(ink: Srgb8, surfaces: &[Rgb]) -> f32 {
    surfaces.iter().map(|s| ratio_encoded(ink.encoded(), *s)).fold(f64::MAX, f64::min) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct SurfaceColours {
    pub calm: Srgb8,
    pub lit: Srgb8,
    pub flat: Srgb8,
    pub lit_saturated: Srgb8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InkContrast {
    pub role: ColourRole,
    pub worst: f32,
    pub worst_unsaturated: f32,
    pub calm: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct MarkContrast {
    pub worst: f32,
    pub worst_unsaturated: f32,
    pub calm: f32,
    pub worst_slot: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PaletteReport {
    pub adjacent_cvd: f32,
    pub adjacent_normal: f32,
    pub touching_safe: usize,
    pub touching_cvd: f32,
    pub touching_normal: f32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct GateReport {
    pub surfaces: SurfaceColours,
    pub text: Vec<InkContrast>,
    pub marks: MarkContrast,
    pub palette: PaletteReport,
}

pub(crate) fn check(colours: &ColourRoles, series: &Palette, mode: Mode) -> Result<GateReport, ThemeError> {
    let surfaces = PanelSurfaces::of(|role| colours.get(role));
    let all = surfaces.all();
    let plain = surfaces.unsaturated();
    let mut text = Vec::with_capacity(GATE.text_roles.len());
    for role in GATE.text_roles {
        let ink = colours.get(role).srgb;
        let measured = InkContrast {
            role,
            worst: worst(ink, &all),
            worst_unsaturated: worst(ink, &plain),
            calm: worst(ink, &[surfaces.calm]),
        };
        if f64::from(measured.worst) < GATE.text {
            return Err(ThemeError::TextBelowGate { role, ratio: measured.worst, min: GATE.text as f32 });
        }
        text.push(measured);
    }
    let mut marks = MarkContrast { worst: f32::MAX, worst_unsaturated: f32::MAX, calm: f32::MAX, worst_slot: 0 };
    for (slot, c) in series.colours().iter().enumerate() {
        let w = worst(c.srgb, &all);
        if f64::from(w) < GATE.marks {
            return Err(ThemeError::MarkBelowGate { slot, ratio: w, min: GATE.marks as f32 });
        }
        if w < marks.worst {
            marks.worst = w;
            marks.worst_slot = slot;
        }
        marks.worst_unsaturated = marks.worst_unsaturated.min(worst(c.srgb, &plain));
        marks.calm = marks.calm.min(worst(c.srgb, &[surfaces.calm]));
    }
    let palette = check_palette(series, mode)?;
    let round = |rgb: Rgb| quantise(rgb.map(decode));
    Ok(GateReport {
        surfaces: SurfaceColours {
            calm: round(surfaces.calm),
            lit: round(surfaces.lit),
            flat: round(surfaces.flat),
            lit_saturated: round(surfaces.lit_saturated),
        },
        text,
        marks,
        palette,
    })
}

fn check_palette(series: &Palette, mode: Mode) -> Result<PaletteReport, ThemeError> {
    let (lo, hi) = GATE.lightness_band[match mode {
        Mode::Dark => 0,
        Mode::Light => 1,
    }];
    for (slot, c) in series.colours().iter().enumerate() {
        let lch = c.srgb.oklch();
        if lch.l < lo || lch.l > hi {
            return Err(ThemeError::SeriesOutsideBand { slot, lightness: lch.l as f32 });
        }
        if lch.c < GATE.chroma_floor {
            return Err(ThemeError::SeriesBelowChroma { slot, chroma: lch.c as f32 });
        }
    }
    let n = series.len();
    let adjacent: Vec<(usize, usize)> = (1..n).map(|i| (i - 1, i)).collect();
    let (cvd, cvd_pair, cvd_vision) = worst_pair(series, &adjacent, &[Vision::Protan, Vision::Deutan]);
    if f64::from(cvd) < GATE.cvd_target {
        return Err(ThemeError::SeriesTooClose { slots: cvd_pair, vision: cvd_vision, delta_e: cvd, min: GATE.cvd_target as f32 });
    }
    let (normal, normal_pair, _) = worst_pair(series, &adjacent, &[Vision::Normal]);
    if f64::from(normal) < GATE.normal_floor {
        return Err(ThemeError::SeriesTooClose {
            slots: normal_pair,
            vision: Vision::Normal,
            delta_e: normal,
            min: GATE.normal_floor as f32,
        });
    }
    let touching_safe = series.touching_safe();
    let pairs: Vec<(usize, usize)> = (0..touching_safe).flat_map(|i| (i + 1..touching_safe).map(move |j| (i, j))).collect();
    let (touching_cvd, _, _) = worst_pair(series, &pairs, &[Vision::Protan, Vision::Deutan]);
    let (touching_normal, _, _) = worst_pair(series, &pairs, &[Vision::Normal]);
    Ok(PaletteReport { adjacent_cvd: cvd, adjacent_normal: normal, touching_safe, touching_cvd, touching_normal })
}

fn worst_pair(series: &Palette, pairs: &[(usize, usize)], visions: &[Vision]) -> (f32, (usize, usize), Vision) {
    let mut out = (f32::MAX, (0, 0), Vision::Normal);
    for &vision in visions {
        for &(i, j) in pairs {
            let d = series.delta_e(i, j, vision);
            if d < out.0 {
                out = (d, (i, j), vision);
            }
        }
    }
    out
}

pub(crate) fn passes_together(series: &Palette, count: usize) -> bool {
    (0..count).all(|i| {
        (i + 1..count).all(|j| {
            [Vision::Protan, Vision::Deutan].iter().all(|&v| f64::from(series.delta_e(i, j, v)) >= GATE.cvd_target)
                && f64::from(series.delta_e(i, j, Vision::Normal)) >= GATE.normal_floor
        })
    })
}
