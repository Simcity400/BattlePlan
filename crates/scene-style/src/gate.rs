use crate::colour::{self, Colour, Rgb, Srgb8, decode, encode, luminance_encoded, quantise};
use crate::generated::{
    BACKDROP_CANVAS, BACKDROP_LIGHTS, ColourRole, ColourRoles, GATE, GLASS_BLEND, GLASS_PANEL, GLASS_SATURATION,
};
use crate::glass::Blend;
use crate::palette::{Palette, Vision};
use crate::theme::{Mode, ThemeError};

pub(crate) type Span = [Rgb; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelSurfaces {
    pub calm: Rgb,
    pub lit: Rgb,
    pub lit_saturated: Rgb,
    pub flat: Rgb,
    every: [Span; 3],
    unsaturated: [Span; 2],
}

fn layer(c: Colour, bottom: Rgb) -> Rgb {
    compose(c.srgb.encoded(), f64::from(c.alpha), bottom)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Panel {
    pub canvas: Colour,
    pub lights: [Colour; BACKDROP_LIGHTS.len()],
    pub tint: Colour,
    pub flat_tint: Colour,
}

impl Panel {
    pub fn of(get: impl Fn(ColourRole) -> Colour) -> Self {
        let spec = GLASS_PANEL.spec();
        Self { canvas: get(BACKDROP_CANVAS), lights: BACKDROP_LIGHTS.map(&get), tint: get(spec.tint), flat_tint: get(spec.flat_tint) }
    }

    pub fn drawn(&self, cover: impl Fn(usize) -> f64) -> [Rgb; 3] {
        let backdrop = self.lights.iter().enumerate().fold(self.canvas.srgb.encoded(), |acc, (i, light)| {
            let c = cover(i);
            if c > 0.0 { compose(light.srgb.encoded(), f64::from(light.alpha) * c, acc) } else { acc }
        });
        [layer(self.tint, backdrop), layer(self.tint, saturated(backdrop)), layer(self.flat_tint, backdrop)]
    }

}

pub(crate) fn calm(get: impl Fn(ColourRole) -> Colour) -> Rgb {
    layer(get(GLASS_PANEL.spec().tint), get(BACKDROP_CANVAS).srgb.encoded())
}

impl PanelSurfaces {
    pub fn of(get: impl Fn(ColourRole) -> Colour) -> Self {
        Self::over(&Panel::of(get))
    }

    pub fn over(panel: &Panel) -> Self {
        let corner = |lit: usize| panel.drawn(|i| if lit >> i & 1 == 1 { 1.0 } else { 0.0 });
        let corners = 1usize << BACKDROP_LIGHTS.len();
        let mut spans = [[[f64::MAX; 3], [f64::MIN; 3]]; 3];
        for lit in 0..corners {
            for (span, surface) in spans.iter_mut().zip(corner(lit)) {
                for i in 0..3 {
                    span[0][i] = span[0][i].min(surface[i]);
                    span[1][i] = span[1][i].max(surface[i]);
                }
            }
        }
        let [plain, sat, flat] = spans;
        let (none, all) = (corner(0), corner(corners - 1));
        Self {
            calm: none[0],
            lit: all[0],
            lit_saturated: all[1],
            flat: none[2],
            every: [plain, sat, flat],
            unsaturated: [plain, flat],
        }
    }

    pub fn all(&self) -> &[Span] {
        &self.every
    }

    fn unsaturated(&self) -> &[Span] {
        &self.unsaturated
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

pub(crate) fn ink_worst(ink: Srgb8, alpha: f32, surfaces: &[Span]) -> f64 {
    let (top, alpha) = (ink.encoded(), f64::from(alpha));
    let worst = |&[low, high]: &Span| {
        let (panel_low, panel_high) = (luminance_encoded(low), luminance_encoded(high));
        let (ink_low, ink_high) = (luminance_encoded(compose(top, alpha, low)), luminance_encoded(compose(top, alpha, high)));
        if ink_low > panel_high {
            (ink_low + 0.05) / (panel_high + 0.05)
        } else if ink_high < panel_low {
            (panel_low + 0.05) / (ink_high + 0.05)
        } else {
            1.0
        }
    };
    surfaces.iter().map(worst).fold(f64::MAX, f64::min)
}

fn worst(ink: Colour, surfaces: &[Span]) -> f64 {
    ink_worst(ink.srgb, ink.alpha, surfaces)
}

pub(crate) fn fill_contrast(colours: &ColourRoles, fill: Colour) -> Result<f32, ThemeError> {
    let ratio = worst(fill, PanelSurfaces::of(|role| colours.get(role)).all());
    if ratio < GATE.marks {
        return Err(ThemeError::FillBelowGate { ratio: ratio as f32, min: GATE.marks as f32 });
    }
    Ok(ratio as f32)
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
    pub weakest: WeakestMark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeakestMark {
    Slot(usize),
    Role(ColourRole),
}

impl Default for WeakestMark {
    fn default() -> Self {
        Self::Slot(0)
    }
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
        let ink = colours.get(role);
        let w = worst(ink, all);
        if w < GATE.text {
            return Err(ThemeError::TextBelowGate { role, ratio: w as f32, min: GATE.text as f32 });
        }
        text.push(InkContrast {
            role,
            worst: w as f32,
            worst_unsaturated: worst(ink, plain) as f32,
            calm: worst(ink, &[[surfaces.calm; 2]]) as f32,
        });
    }
    let mut marks = MarkContrast { worst: f32::MAX, worst_unsaturated: f32::MAX, calm: f32::MAX, weakest: WeakestMark::default() };
    for (slot, c) in series.colours().iter().enumerate() {
        let w = worst(*c, all);
        if w < GATE.marks {
            return Err(ThemeError::MarkBelowGate { slot, ratio: w as f32, min: GATE.marks as f32 });
        }
        let w = w as f32;
        if w < marks.worst {
            marks.worst = w;
            marks.weakest = WeakestMark::Slot(slot);
        }
        marks.worst_unsaturated = marks.worst_unsaturated.min(worst(*c, plain) as f32);
        marks.calm = marks.calm.min(worst(*c, &[[surfaces.calm; 2]]) as f32);
    }
    for role in GATE.mark_roles {
        let ink = colours.get(role);
        let w = worst(ink, all);
        if w < GATE.marks {
            return Err(ThemeError::MarkRoleBelowGate { role, ratio: w as f32, min: GATE.marks as f32 });
        }
        let w = w as f32;
        if w < marks.worst {
            marks.worst = w;
            marks.weakest = WeakestMark::Role(role);
        }
        marks.worst_unsaturated = marks.worst_unsaturated.min(worst(ink, plain) as f32);
        marks.calm = marks.calm.min(worst(ink, &[[surfaces.calm; 2]]) as f32);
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
    if cvd < GATE.cvd_target {
        return Err(ThemeError::SeriesTooClose {
            slots: cvd_pair,
            vision: cvd_vision,
            delta_e: cvd as f32,
            min: GATE.cvd_target as f32,
        });
    }
    let (normal, normal_pair, _) = worst_pair(series, &adjacent, &[Vision::Normal]);
    if normal < GATE.normal_floor {
        return Err(ThemeError::SeriesTooClose {
            slots: normal_pair,
            vision: Vision::Normal,
            delta_e: normal as f32,
            min: GATE.normal_floor as f32,
        });
    }
    let touching_safe = series.touching_safe();
    let pairs: Vec<(usize, usize)> = (0..touching_safe).flat_map(|i| (i + 1..touching_safe).map(move |j| (i, j))).collect();
    let (touching_cvd, _, _) = worst_pair(series, &pairs, &[Vision::Protan, Vision::Deutan]);
    let (touching_normal, _, _) = worst_pair(series, &pairs, &[Vision::Normal]);
    Ok(PaletteReport {
        adjacent_cvd: cvd as f32,
        adjacent_normal: normal as f32,
        touching_safe,
        touching_cvd: touching_cvd as f32,
        touching_normal: touching_normal as f32,
    })
}

fn worst_pair(series: &Palette, pairs: &[(usize, usize)], visions: &[Vision]) -> (f64, (usize, usize), Vision) {
    let mut out = (f64::MAX, (0, 0), Vision::Normal);
    for &vision in visions {
        for &(i, j) in pairs {
            let d = series.distance(i, j, vision);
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
            [Vision::Protan, Vision::Deutan].iter().all(|&v| series.distance(i, j, v) >= GATE.cvd_target)
                && series.distance(i, j, Vision::Normal) >= GATE.normal_floor
        })
    })
}
