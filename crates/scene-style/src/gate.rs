use crate::colour::{self, Colour, Rgb, Srgb8, decode, luminance_encoded, quantise};
use crate::generated::{ColourRole, ColourRoles, GlassSurface};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ground {
    Glass(GlassSurface),
    Backdrop,
}

impl Ground {
    pub const COUNT: usize = GlassSurface::COUNT + 1;
    pub const PANEL: Self = Self::Glass(GlassSurface::Panel);

    pub fn all() -> [Self; Self::COUNT] {
        std::array::from_fn(|i| GlassSurface::ALL.get(i).map_or(Self::Backdrop, |&surface| Self::Glass(surface)))
    }

    pub fn index(self) -> usize {
        match self {
            Self::Glass(surface) => surface as usize,
            Self::Backdrop => GlassSurface::COUNT,
        }
    }
}

pub(crate) struct GateDesign {
    pub canvas: ColourRole,
    pub lights: &'static [ColourRole],
    pub glass: [(ColourRole, ColourRole); GlassSurface::COUNT],
    pub saturation: f32,
    pub text: f64,
    pub marks: f64,
    pub cvd_target: f64,
    pub normal_floor: f64,
    pub series_apart: f64,
    pub chroma_floor: f64,
    pub lightness_band: [(f64, f64); 2],
    pub pairings: &'static [Pairing],
    pub pending: &'static [(&'static str, f64)],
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
    pub saturation: f32,
}

impl Panel {
    pub fn of(design: &GateDesign, get: impl Fn(ColourRole) -> Colour) -> Self {
        Self::on(design, Ground::PANEL, get)
    }

    pub fn on(design: &GateDesign, ground: Ground, get: impl Fn(ColourRole) -> Colour) -> Self {
        let canvas = get(design.canvas);
        let (tint, flat_tint, saturation) = match ground {
            Ground::Glass(surface) => {
                let (tint, flat) = design.glass[surface as usize];
                (get(tint), get(flat), design.saturation)
            }
            Ground::Backdrop => (canvas.with_alpha(0.0), canvas.with_alpha(0.0), 1.0),
        };
        Self { canvas, lights: design.lights.iter().map(|&role| get(role)).collect(), tint, flat_tint, saturation }
    }

    fn fold(&self, row: Rgb) -> [f64; 2] {
        let dot = |c: Rgb| row[0] * c[0] + row[1] * c[1] + row[2] * c[2];
        let start = dot(self.canvas.srgb.encoded());
        self.lights.iter().fold([start, start], |[low, high], light| {
            let (a, z) = (colour::packed_alpha(light.alpha), dot(light.srgb.encoded()));
            [low.min((1.0 - a) * low + a * z), high.max((1.0 - a) * high + a * z)]
        })
    }

    pub fn drawn(&self, cover: impl Fn(usize) -> f64) -> [Rgb; 3] {
        let backdrop = self.lights.iter().enumerate().fold(self.canvas.srgb.encoded(), |acc, (i, light)| {
            let c = cover(i);
            if c > 0.0 { compose(light.srgb.encoded(), colour::packed_alpha(light.alpha) * c, acc) } else { acc }
        });
        let saturated = colour::saturate(backdrop, f64::from(self.saturation));
        [layer(self.tint, backdrop), layer(self.tint, saturated), layer(self.flat_tint, backdrop)]
    }
}

fn layer(c: Colour, bottom: Rgb) -> Rgb {
    compose(c.srgb.encoded(), colour::packed_alpha(c.alpha), bottom)
}

pub(crate) fn calm(design: &GateDesign, get: impl Fn(ColourRole) -> Colour) -> Rgb {
    layer(get(design.glass[GlassSurface::Panel as usize].0), get(design.canvas).srgb.encoded())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Against<'s> {
    spans: &'s [Span],
}

impl<'s> Against<'s> {
    pub fn new(spans: &'s [Span]) -> Self {
        Self { spans }
    }

    pub fn worst(self, ink: Colour) -> f64 {
        let (top, alpha) = (ink.srgb.encoded(), colour::packed_alpha(ink.alpha));
        let worst = |&[low, high]: &Span| {
            let (panel_low, panel_high) = (luminance_encoded(low), luminance_encoded(high));
            let ink_low = luminance_encoded(compose(top, alpha, low));
            let ink_high = luminance_encoded(compose(top, alpha, high));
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
            [0, 1].map(|end| [ends[0][end], ends[1][end], ends[2][end]])
        };
        let [low, high] = backdrop(identity, false);
        let [sat_low, sat_high] = backdrop(colour::saturation_rows(f64::from(panel.saturation)), true);
        let over = |tint: Colour, [low, high]: [Rgb; 2]| [layer(tint, low), layer(tint, high)];
        let (plain, sat, flat) = (over(panel.tint, [low, high]), over(panel.tint, [sat_low, sat_high]), over(panel.flat_tint, [low, high]));
        let (none, all) = (panel.drawn(|_| 0.0), panel.drawn(|_| 1.0));
        Ok(Self {
            calm: none[0],
            lit: all[0],
            lit_saturated: all[1],
            flat: none[2],
            every: [plain, sat, flat],
            unsaturated: [plain, flat],
            calm_only: [[none[0]; 2]],
        })
    }

    pub fn all(&self) -> Against<'_> {
        Against::new(&self.every)
    }

    #[cfg(test)]
    pub fn spans(&self) -> &[Span; 3] {
        &self.every
    }

    pub(crate) fn under(&self, bands: &[Colour]) -> Layered {
        let lay = |c: Rgb| bands.iter().fold(c, |acc, &band| layer(band, acc));
        let span = |[low, high]: Span| [lay(low), lay(high)];
        Layered { every: self.every.map(span), unsaturated: self.unsaturated.map(span), calm: self.calm_only.map(span) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkGround {
    every: Option<[Span; 3]>,
    floor: f64,
    lighter: bool,
    band: (f64, f64),
    apart: f64,
}

impl MarkGround {
    pub(crate) fn on(design: &GateDesign, mode: Mode, get: impl Fn(ColourRole) -> Colour) -> Self {
        let every = PanelSurfaces::over(&Panel::of(design, get)).ok().map(|s| s.every);
        Self { every, floor: design.marks, lighter: mode == Mode::Dark, band: design.lightness_band[mode.index()], apart: design.series_apart }
    }

    pub fn floored(&self, srgb: Srgb8) -> Srgb8 {
        self.every.and_then(|spans| crate::theme::solve_mark(srgb, Against::new(&spans), self.floor, self.lighter)).unwrap_or(srgb)
    }

    pub fn steps(&self, base: Srgb8) -> Vec<Srgb8> {
        let lch = base.oklch();
        let (lo, hi) = self.band;
        let gap = self.apart / 100.0;
        let count = if gap > 0.0 && hi > lo { ((hi - lo) / gap).floor() as usize + 1 } else { 1 };
        let mut at: Vec<f64> = (0..count).map(|i| if count > 1 { lo + (hi - lo) * i as f64 / (count - 1) as f64 } else { lch.l }).collect();
        at.sort_by(|a, b| (a - lch.l).abs().total_cmp(&(b - lch.l).abs()).then(b.total_cmp(a)));
        let mut out: Vec<Srgb8> = Vec::with_capacity(count);
        for l in at {
            let step = self.floored(colour::Oklch { l, ..lch }.srgb());
            if out.iter().all(|&o| distance(o, step, Vision::Normal) >= self.apart) {
                out.push(step);
            }
        }
        out
    }

    pub fn steps_beside(&self, base: Srgb8) -> Vec<Srgb8> {
        let (apart, alike): (Vec<Srgb8>, Vec<Srgb8>) = self.steps(base).into_iter().partition(|&step| distance(step, base, Vision::Normal) >= self.apart);
        apart.into_iter().chain(alike).collect()
    }

    pub fn contrast(&self, srgb: Srgb8) -> f32 {
        self.every.map_or(f32::MAX, |spans| Against::new(&spans).worst(Colour::opaque(srgb)) as f32)
    }
}

pub(crate) struct Layered {
    every: [Span; 3],
    unsaturated: [Span; 2],
    calm: [Span; 1],
}

impl Layered {
    pub(crate) fn all(&self) -> Against<'_> {
        Against::new(&self.every)
    }
}

pub(crate) struct Grounds([Option<PanelSurfaces>; Ground::COUNT]);

impl Grounds {
    pub fn over(panels: &[Panel; Ground::COUNT], used: impl IntoIterator<Item = Ground>) -> Result<Self, ThemeError> {
        let mut grounds = [None; Ground::COUNT];
        for ground in used {
            if grounds[ground.index()].is_none() {
                grounds[ground.index()] = Some(PanelSurfaces::over(&panels[ground.index()])?);
            }
        }
        Ok(Self(grounds))
    }

    pub fn get(&self, ground: Ground) -> &PanelSurfaces {
        self.0[ground.index()].as_ref().expect("every ground a pairing names is measured")
    }
}

fn measure(grounds: &Grounds, ink: &Ink) -> [f64; 3] {
    ink.on.iter().fold([f64::MAX; 3], |acc, (ground, bands)| {
        let l = grounds.get(*ground).under(bands);
        let w = [&l.every[..], &l.unsaturated, &l.calm].map(|spans| Against::new(spans).worst(ink.colour));
        [acc[0].min(w[0]), acc[1].min(w[1]), acc[2].min(w[2])]
    })
}

fn compose(top: Rgb, alpha: f64, bottom: Rgb) -> Rgb {
    colour::over_encoded(top, alpha, bottom)
}

fn in_range(name: impl FnOnce() -> String, c: Colour) -> Result<(), ThemeError> {
    if c.alpha.is_finite() && (0.0..=1.0).contains(&c.alpha) {
        return Ok(());
    }
    Err(ThemeError::AlphaOutOfRange { colour: name(), alpha: c.alpha })
}

pub(crate) fn fill_inks(inks: [Colour; 2], floor: f64) -> Result<f64, ThemeError> {
    if let Some(ink) = inks.iter().find(|ink| ink.alpha < 1.0) {
        return Err(ThemeError::FillInkTranslucent { alpha: ink.alpha });
    }
    let [a, b] = inks.map(|ink| luminance_encoded(ink.srgb.encoded()) + 0.05);
    let worst = (a.max(b) / a.min(b)).sqrt();
    if worst < floor {
        return Err(ThemeError::FillInksBelowGate { ratio: worst as f32, min: floor as f32 });
    }
    Ok(worst)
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
    pub name: &'static str,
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
    Pairing(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingFigure {
    pub name: &'static str,
    pub worst: f32,
    pub min: f32,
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
    pub pending: Vec<PendingFigure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PairingInk {
    Role(ColourRole),
    Series,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pairing {
    pub name: &'static str,
    pub ink: PairingInk,
    pub text: bool,
    pub on: &'static [(Ground, &'static [(ColourRole, f32)])],
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ink {
    pub name: &'static str,
    pub colour: Colour,
    pub on: Vec<(Ground, Vec<Colour>)>,
}

impl Ink {
    pub fn on_panel(name: &'static str, colour: Colour) -> Self {
        Self { name, colour, on: vec![(Ground::PANEL, Vec::new())] }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gate<'a> {
    pub grounds: [Panel; Ground::COUNT],
    pub text: Vec<Ink>,
    pub text_floor: f64,
    pub marks: Vec<Ink>,
    pub mark_floor: f64,
    pub series: &'a [Colour],
    pub palette: PaletteRules,
    pub pending: Vec<(&'static str, f64)>,
    pub fill_inks: [Colour; 2],
}

impl<'a> Gate<'a> {
    #[cfg(test)]
    pub fn panel(&self) -> &Panel {
        &self.grounds[Ground::PANEL.index()]
    }

    pub fn of(design: &GateDesign, colours: &ColourRoles, series: &'a [Colour], mode: Mode) -> Self {
        let faded = |role: ColourRole, opacity: f32| {
            let c = colours.get(role);
            c.with_alpha(c.alpha * opacity)
        };
        let inks = |p: &Pairing| -> Vec<Ink> {
            let on: Vec<(Ground, Vec<Colour>)> = p.on.iter().map(|&(ground, bands)| (ground, bands.iter().map(|&(role, opacity)| faded(role, opacity)).collect())).collect();
            let colours: Vec<Colour> = match p.ink {
                PairingInk::Role(role) => vec![faded(role, p.opacity)],
                PairingInk::Series => series.iter().map(|c| c.with_alpha(c.alpha * p.opacity)).collect(),
            };
            colours.into_iter().map(|colour| Ink { name: p.name, colour, on: on.clone() }).collect()
        };
        Self {
            grounds: Ground::all().map(|ground| Panel::on(design, ground, |role| colours.get(role))),
            text: design.pairings.iter().filter(|p| p.text).flat_map(inks).collect(),
            text_floor: design.text,
            marks: design.pairings.iter().filter(|p| !p.text).flat_map(inks).collect(),
            mark_floor: design.marks,
            series,
            palette: design.palette(mode),
            pending: design.pending.to_vec(),
            fill_inks: [ColourRole::FillInkLight, ColourRole::FillInkDark].map(|role| colours.get(role)),
        }
    }
}

pub(crate) fn check(gate: &Gate) -> Result<GateReport, ThemeError> {
    let used = gate.text.iter().chain(&gate.marks).flat_map(|ink| ink.on.iter().map(|&(ground, _)| ground));
    let grounds = Grounds::over(&gate.grounds, std::iter::once(Ground::PANEL).chain(used))?;
    let surfaces = *grounds.get(Ground::PANEL);
    for ink in gate.text.iter().chain(&gate.marks) {
        in_range(|| ink.name.to_owned(), ink.colour)?;
        for band in ink.on.iter().flat_map(|(_, bands)| bands) {
            in_range(|| format!("a surface under {}", ink.name), *band)?;
        }
    }
    for (slot, &c) in gate.series.iter().enumerate() {
        in_range(|| format!("series slot {}", slot + 1), c)?;
    }
    let mut pending = Vec::new();
    let mut held = |name: &'static str, w: f64, floor: f64| -> Result<bool, ThemeError> {
        let Some(&(_, at)) = gate.pending.iter().find(|(n, _)| *n == name) else { return Ok(false) };
        if w < at {
            return Err(ThemeError::PendingBelowRecord { name, ratio: w as f32, at: at as f32, min: floor as f32 });
        }
        pending.push(PendingFigure { name, worst: w as f32, min: floor as f32 });
        Ok(true)
    };
    fill_inks(gate.fill_inks, gate.text_floor)?;
    let mut text = Vec::with_capacity(gate.text.len());
    for ink in &gate.text {
        let [w, unsaturated, calm] = measure(&grounds, ink);
        if held(ink.name, w, gate.text_floor)? {
            continue;
        }
        if w < gate.text_floor {
            return Err(ThemeError::TextBelowGate { name: ink.name, ratio: w as f32, min: gate.text_floor as f32 });
        }
        text.push(InkContrast { name: ink.name, worst: w as f32, worst_unsaturated: unsaturated as f32, calm: calm as f32 });
    }
    let (mut weakest, mut worst, mut worst_unsaturated, mut worst_calm) = (WeakestMark::default(), f64::MAX, f64::MAX, f64::MAX);
    let slots = gate.series.iter().enumerate().map(|(slot, &c)| (WeakestMark::Slot(slot), Ink::on_panel("", c)));
    let pairings = gate.marks.iter().map(|ink| (WeakestMark::Pairing(ink.name), ink.clone()));
    for (mark, ink) in slots.chain(pairings) {
        let [w, unsaturated, calm] = measure(&grounds, &ink);
        if let WeakestMark::Pairing(name) = mark
            && held(name, w, gate.mark_floor)?
        {
            continue;
        }
        if w < gate.mark_floor {
            let (ratio, min) = (w as f32, gate.mark_floor as f32);
            return Err(match mark {
                WeakestMark::Slot(slot) => ThemeError::MarkBelowGate { slot, ratio, min },
                WeakestMark::Pairing(name) => ThemeError::MarkRoleBelowGate { name, ratio, min },
            });
        }
        if w < worst {
            (worst, weakest) = (w, mark);
        }
        worst_unsaturated = worst_unsaturated.min(unsaturated);
        worst_calm = worst_calm.min(calm);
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
        pending,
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
