use crate::colour::{self, Colour, Rgb, Srgb8, decode, encode, luminance_encoded, quantise};
use crate::generated::{ColourRole, ColourRoles};
use crate::glass::Blend;
use crate::palette::{Vision, distance};
use crate::theme::{Mode, ThemeError};

pub(crate) type Span = [Rgb; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaletteRules {
    pub cvd_target: f64,
    pub normal_floor: f64,
    pub chroma_floor: f64,
    pub lightness: (f64, f64),
}

pub(crate) struct GateDesign {
    pub canvas: ColourRole,
    pub lights: &'static [ColourRole],
    pub tint: ColourRole,
    pub flat_tint: ColourRole,
    pub blend: Blend,
    pub saturation: f32,
    pub text: f64,
    pub text_roles: &'static [ColourRole],
    pub marks: f64,
    pub mark_roles: &'static [ColourRole],
    pub cvd_target: f64,
    pub normal_floor: f64,
    pub chroma_floor: f64,
    pub lightness_band: [(f64, f64); 2],
}

impl GateDesign {
    pub fn palette(&self, mode: Mode) -> PaletteRules {
        PaletteRules {
            cvd_target: self.cvd_target,
            normal_floor: self.normal_floor,
            chroma_floor: self.chroma_floor,
            lightness: self.lightness_band[mode.index()],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Panel {
    pub canvas: Colour,
    pub lights: Vec<Colour>,
    pub tint: Colour,
    pub flat_tint: Colour,
    pub blend: Blend,
    pub saturation: f32,
}

impl Panel {
    pub fn of(design: &GateDesign, get: impl Fn(ColourRole) -> Colour) -> Self {
        Self {
            canvas: get(design.canvas),
            lights: design.lights.iter().map(|&role| get(role)).collect(),
            tint: get(design.tint),
            flat_tint: get(design.flat_tint),
            blend: design.blend,
            saturation: design.saturation,
        }
    }

    fn layer(&self, c: Colour, bottom: Rgb) -> Rgb {
        compose(self.blend, c.srgb.encoded(), f64::from(c.alpha), bottom)
    }

    fn to_space(&self, c: Colour) -> Rgb {
        let encoded = c.srgb.encoded();
        match self.blend {
            Blend::Srgb => encoded,
            Blend::Linear => encoded.map(decode),
        }
    }

    fn from_space(&self, c: Rgb) -> Rgb {
        match self.blend {
            Blend::Srgb => c,
            Blend::Linear => c.map(encode),
        }
    }

    fn fold(&self, row: Rgb) -> [f64; 2] {
        let dot = |c: Rgb| row[0] * c[0] + row[1] * c[1] + row[2] * c[2];
        let start = dot(self.to_space(self.canvas));
        self.lights.iter().fold([start, start], |[low, high], light| {
            let (a, z) = (f64::from(light.alpha), dot(self.to_space(*light)));
            [low.min((1.0 - a) * low + a * z), high.max((1.0 - a) * high + a * z)]
        })
    }

    pub fn drawn(&self, cover: impl Fn(usize) -> f64) -> [Rgb; 3] {
        let backdrop = self.lights.iter().enumerate().fold(self.canvas.srgb.encoded(), |acc, (i, light)| {
            let c = cover(i);
            if c > 0.0 { compose(self.blend, light.srgb.encoded(), f64::from(light.alpha) * c, acc) } else { acc }
        });
        let saturated = saturate(self.blend, self.saturation, backdrop);
        [self.layer(self.tint, backdrop), self.layer(self.tint, saturated), self.layer(self.flat_tint, backdrop)]
    }
}

pub(crate) fn calm(design: &GateDesign, get: impl Fn(ColourRole) -> Colour) -> Rgb {
    let (tint, canvas) = (get(design.tint), get(design.canvas));
    compose(design.blend, tint.srgb.encoded(), f64::from(tint.alpha), canvas.srgb.encoded())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Against<'s> {
    blend: Blend,
    spans: &'s [Span],
}

impl<'s> Against<'s> {
    pub fn new(blend: Blend, spans: &'s [Span]) -> Self {
        Self { blend, spans }
    }

    pub fn worst(self, ink: Colour) -> f64 {
        let (top, alpha) = (ink.srgb.encoded(), f64::from(ink.alpha));
        let worst = |&[low, high]: &Span| {
            let (panel_low, panel_high) = (luminance_encoded(low), luminance_encoded(high));
            let ink_low = luminance_encoded(compose(self.blend, top, alpha, low));
            let ink_high = luminance_encoded(compose(self.blend, top, alpha, high));
            if ink_low > panel_high {
                (ink_low + 0.05) / (panel_high + 0.05)
            } else if ink_high < panel_low {
                (panel_low + 0.05) / (ink_high + 0.05)
            } else {
                1.0
            }
        };
        self.spans.iter().map(worst).fold(f64::MAX, f64::min)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelSurfaces {
    pub calm: Rgb,
    pub lit: Rgb,
    pub lit_saturated: Rgb,
    pub flat: Rgb,
    blend: Blend,
    every: [Span; 3],
    unsaturated: [Span; 2],
    calm_only: [Span; 1],
}

impl PanelSurfaces {
    pub fn over(panel: &Panel) -> Result<Self, ThemeError> {
        if panel.canvas.alpha != 1.0 {
            return Err(ThemeError::CanvasTranslucent { alpha: panel.canvas.alpha });
        }
        for (i, light) in panel.lights.iter().enumerate() {
            in_range(|| format!("backdrop light {}", i + 1), *light)?;
        }
        in_range(|| "the panel tint".to_owned(), panel.tint)?;
        in_range(|| "the flat panel tint".to_owned(), panel.flat_tint)?;
        let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let backdrop = |rows: [Rgb; 3], clip: bool| {
            let ends = rows.map(|row| panel.fold(row).map(|v| if clip { v.clamp(0.0, 1.0) } else { v }));
            [0, 1].map(|end| panel.from_space([ends[0][end], ends[1][end], ends[2][end]]))
        };
        let [low, high] = backdrop(identity, false);
        let [sat_low, sat_high] = backdrop(colour::saturation_rows(f64::from(panel.saturation)), true);
        let over = |tint: Colour, [low, high]: [Rgb; 2]| [panel.layer(tint, low), panel.layer(tint, high)];
        let (plain, sat, flat) = (over(panel.tint, [low, high]), over(panel.tint, [sat_low, sat_high]), over(panel.flat_tint, [low, high]));
        let (none, all) = (panel.drawn(|_| 0.0), panel.drawn(|_| 1.0));
        Ok(Self {
            calm: none[0],
            lit: all[0],
            lit_saturated: all[1],
            flat: none[2],
            blend: panel.blend,
            every: [plain, sat, flat],
            unsaturated: [plain, flat],
            calm_only: [[none[0]; 2]],
        })
    }

    pub fn all(&self) -> Against<'_> {
        Against::new(self.blend, &self.every)
    }

    #[cfg(test)]
    pub fn spans(&self) -> &[Span; 3] {
        &self.every
    }

    fn unsaturated(&self) -> Against<'_> {
        Against::new(self.blend, &self.unsaturated)
    }

    fn calm_only(&self) -> Against<'_> {
        Against::new(self.blend, &self.calm_only)
    }
}

fn compose(blend: Blend, top: Rgb, alpha: f64, bottom: Rgb) -> Rgb {
    match blend {
        Blend::Srgb => colour::over_encoded(top, alpha, bottom),
        Blend::Linear => colour::over_linear(top, alpha, bottom),
    }
}

fn saturate(blend: Blend, amount: f32, rgb: Rgb) -> Rgb {
    let amount = f64::from(amount);
    match blend {
        Blend::Srgb => colour::saturate(rgb, amount),
        Blend::Linear => colour::saturate(rgb.map(decode), amount).map(encode),
    }
}

fn in_range(name: impl FnOnce() -> String, c: Colour) -> Result<(), ThemeError> {
    if c.alpha.is_finite() && (0.0..=1.0).contains(&c.alpha) {
        return Ok(());
    }
    Err(ThemeError::AlphaOutOfRange { colour: name(), alpha: c.alpha })
}

pub(crate) fn fill_contrast(panel: &Panel, floor: f64, fill: Colour) -> Result<f32, ThemeError> {
    in_range(|| "the fill".to_owned(), fill)?;
    let ratio = PanelSurfaces::over(panel)?.all().worst(fill);
    if ratio < floor {
        return Err(ThemeError::FillBelowGate { ratio: ratio as f32, min: floor as f32 });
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

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gate<'a> {
    pub panel: Panel,
    pub text: Vec<(ColourRole, Colour)>,
    pub text_floor: f64,
    pub marks: Vec<(ColourRole, Colour)>,
    pub mark_floor: f64,
    pub series: &'a [Colour],
    pub palette: PaletteRules,
}

impl<'a> Gate<'a> {
    pub fn of(design: &GateDesign, colours: &ColourRoles, series: &'a [Colour], mode: Mode) -> Self {
        let inks = |roles: &[ColourRole]| roles.iter().map(|&role| (role, colours.get(role))).collect();
        Self {
            panel: Panel::of(design, |role| colours.get(role)),
            text: inks(design.text_roles),
            text_floor: design.text,
            marks: inks(design.mark_roles),
            mark_floor: design.marks,
            series,
            palette: design.palette(mode),
        }
    }
}

pub(crate) fn check(gate: &Gate) -> Result<GateReport, ThemeError> {
    let surfaces = PanelSurfaces::over(&gate.panel)?;
    for &(role, ink) in gate.text.iter().chain(&gate.marks) {
        in_range(|| role.name().to_owned(), ink)?;
    }
    for (slot, &c) in gate.series.iter().enumerate() {
        in_range(|| format!("series slot {}", slot + 1), c)?;
    }
    let (all, plain, calm) = (surfaces.all(), surfaces.unsaturated(), surfaces.calm_only());
    let mut text = Vec::with_capacity(gate.text.len());
    for &(role, ink) in &gate.text {
        let w = all.worst(ink);
        if w < gate.text_floor {
            return Err(ThemeError::TextBelowGate { role, ratio: w as f32, min: gate.text_floor as f32 });
        }
        text.push(InkContrast { role, worst: w as f32, worst_unsaturated: plain.worst(ink) as f32, calm: calm.worst(ink) as f32 });
    }
    let (mut weakest, mut worst, mut worst_unsaturated, mut worst_calm) = (WeakestMark::default(), f64::MAX, f64::MAX, f64::MAX);
    let slots = gate.series.iter().enumerate().map(|(slot, &c)| (WeakestMark::Slot(slot), c));
    let roles = gate.marks.iter().map(|&(role, c)| (WeakestMark::Role(role), c));
    for (mark, ink) in slots.chain(roles) {
        let w = all.worst(ink);
        if w < gate.mark_floor {
            let (ratio, min) = (w as f32, gate.mark_floor as f32);
            return Err(match mark {
                WeakestMark::Slot(slot) => ThemeError::MarkBelowGate { slot, ratio, min },
                WeakestMark::Role(role) => ThemeError::MarkRoleBelowGate { role, ratio, min },
            });
        }
        if w < worst {
            (worst, weakest) = (w, mark);
        }
        worst_unsaturated = worst_unsaturated.min(plain.worst(ink));
        worst_calm = worst_calm.min(calm.worst(ink));
    }
    let marks = MarkContrast { worst: worst as f32, worst_unsaturated: worst_unsaturated as f32, calm: worst_calm as f32, weakest };
    let palette = check_palette(gate.series, &gate.palette)?;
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

fn check_palette(series: &[Colour], rules: &PaletteRules) -> Result<PaletteReport, ThemeError> {
    let (lo, hi) = rules.lightness;
    for (slot, c) in series.iter().enumerate() {
        let lch = c.srgb.oklch();
        if lch.l < lo || lch.l > hi {
            return Err(ThemeError::SeriesOutsideBand { slot, lightness: lch.l as f32 });
        }
        if lch.c < rules.chroma_floor {
            return Err(ThemeError::SeriesBelowChroma { slot, chroma: lch.c as f32 });
        }
    }
    let adjacent: Vec<(usize, usize)> = (1..series.len()).map(|i| (i - 1, i)).collect();
    let (cvd, cvd_pair, cvd_vision) = worst_pair(series, &adjacent, &[Vision::Protan, Vision::Deutan]);
    if cvd < rules.cvd_target {
        return Err(ThemeError::SeriesTooClose { slots: cvd_pair, vision: cvd_vision, delta_e: cvd as f32, min: rules.cvd_target as f32 });
    }
    let (normal, normal_pair, _) = worst_pair(series, &adjacent, &[Vision::Normal]);
    if normal < rules.normal_floor {
        return Err(ThemeError::SeriesTooClose {
            slots: normal_pair,
            vision: Vision::Normal,
            delta_e: normal as f32,
            min: rules.normal_floor as f32,
        });
    }
    let touching_safe = touching_safe(series, rules.cvd_target, rules.normal_floor);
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

fn worst_pair(series: &[Colour], pairs: &[(usize, usize)], visions: &[Vision]) -> (f64, (usize, usize), Vision) {
    let mut out = (f64::MAX, (0, 0), Vision::Normal);
    for &vision in visions {
        for &(i, j) in pairs {
            let d = distance(series[i].srgb, series[j].srgb, vision);
            if d < out.0 {
                out = (d, (i, j), vision);
            }
        }
    }
    out
}

pub(crate) fn touching_safe(series: &[Colour], cvd_target: f64, normal_floor: f64) -> usize {
    let apart = |i: usize, j: usize| {
        let (a, b) = (series[i].srgb, series[j].srgb);
        [Vision::Protan, Vision::Deutan].iter().all(|&v| distance(a, b, v) >= cvd_target) && distance(a, b, Vision::Normal) >= normal_floor
    };
    let together = |count: usize| (0..count).all(|i| (i + 1..count).all(|j| apart(i, j)));
    (1..=series.len()).rev().find(|&k| together(k)).unwrap_or(series.len().min(1))
}
