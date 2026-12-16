use std::fmt;
use std::sync::LazyLock;

use crate::appearance::{Appearance, glaze};
use crate::colour::{Colour, Oklch, Srgb8, blend};
use crate::gate::{self, Against, Gate, GateDesign, GateReport, PairingInk, Panel, PanelSurfaces};
use crate::generated::{
    COLOUR_SOURCES, CONTRAST_RANGE, ColourRole, ColourRoles, DARK_INPUTS, DIVERGING, GATE, GlassSurface, LIGHT_INPUTS,
    NEUTRAL_CHROMA_MIN, RESOLVE_ORDER, SEQUENTIAL, SEQUENTIAL_KEEP, SERIES,
};
use crate::library::Overrides;
use crate::palette::{Palette, Ramp, RampKind, Vision};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Dark => 0,
            Self::Light => 1,
        }
    }

    pub const fn other(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeInputs {
    pub mode: Mode,
    pub canvas: Srgb8,
    pub accent: Srgb8,
    pub glow: Srgb8,
    pub contrast: f32,
}

impl ThemeInputs {
    pub const DARK: Self = DARK_INPUTS;
    pub const LIGHT: Self = LIGHT_INPUTS;

    pub fn reference(mode: Mode) -> Self {
        crate::live::get().map_or(
            match mode {
                Mode::Dark => Self::DARK,
                Mode::Light => Self::LIGHT,
            },
            |live| live.inputs[mode.index()],
        )
    }

    fn input(&self, input: Input) -> Srgb8 {
        match input {
            Input::Canvas => self.canvas,
            Input::Accent => self.accent,
            Input::Glow => self.glow,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Canvas,
    Accent,
    Glow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Anchor {
    Input(Input),
    Neutral,
    Role(ColourRole),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    Fixed,
    Offset(Anchor),
    Hue(Anchor),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloorOn {
    Calm,
    Panels,
    Role(ColourRole),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Floor {
    pub ratio: f64,
    pub on: FloorOn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ends {
    pub soft: Colour,
    pub strong: Colour,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rule {
    pub keep: Keep,
    pub floor: Option<Floor>,
    pub contrast: Option<Ends>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Source {
    Literal { srgb: Srgb8, alpha: f32, rule: Rule },
    Input { input: Input, alpha: Option<f32> },
    Role { role: ColourRole, alpha: Option<f32> },
    Floored { role: ColourRole, alpha: Option<f32>, floor: Floor },
    Ramp { ramp: RampKind, step: usize },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloorTarget {
    CalmPanel,
    EveryPanel,
    Role(ColourRole),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ThemeError {
    ContrastOutOfRange { contrast: f32, min: f64, max: f64 },
    FloorUnreachable { role: ColourRole, ratio: f32, on: FloorTarget },
    TextBelowGate { name: &'static str, ratio: f32, min: f32 },
    MarkBelowGate { slot: usize, ratio: f32, min: f32 },
    MarkRoleBelowGate { name: &'static str, ratio: f32, min: f32 },
    FillBelowGate { ratio: f32, min: f32 },
    FillInkTranslucent { alpha: f32 },
    FillInksBelowGate { ratio: f32, min: f32 },
    PendingBelowRecord { name: &'static str, ratio: f32, at: f32, min: f32 },
    CanvasTranslucent { alpha: f32 },
    AlphaOutOfRange { colour: String, alpha: f32 },
    FloorOnTranslucent { role: ColourRole, on: ColourRole, alpha: f32 },
    SeriesOutsideBand { slot: usize, lightness: f32 },
    SeriesBelowChroma { slot: usize, chroma: f32 },
    SeriesTooClose { slots: (usize, usize), vision: Vision, delta_e: f32, min: f32 },
    NoSeriesSlot { slot: usize, slots: usize },
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContrastOutOfRange { contrast, min, max } => {
                write!(f, "contrast {contrast} is outside {min} to {max}")
            }
            Self::FloorUnreachable { role, ratio, on } => {
                let on = match on {
                    FloorTarget::CalmPanel => "the calm panel".to_owned(),
                    FloorTarget::EveryPanel => "every panel surface".to_owned(),
                    FloorTarget::Role(r) => r.name().to_owned(),
                };
                write!(f, "{} cannot reach {ratio}:1 on {on} from these inputs", role.name())
            }
            Self::TextBelowGate { name, ratio, min } => {
                write!(f, "{name} is {ratio:.2}:1 at its worst where it is drawn, below {min}:1 for text")
            }
            Self::MarkBelowGate { slot, ratio, min } => {
                write!(f, "series slot {} is {ratio:.2}:1 at its worst on glass, below {min}:1", slot + 1)
            }
            Self::MarkRoleBelowGate { name, ratio, min } => {
                write!(f, "{name} is {ratio:.2}:1 at its worst where it is drawn, below {min}:1 for a mark")
            }
            Self::PendingBelowRecord { name, ratio, at, min } => {
                write!(f, "{name} is {ratio:.2}:1 at its worst where it is drawn, below {min}:1; it is held at {at}:1 until it reaches that and may not get worse")
            }
            Self::FillBelowGate { ratio, min } => {
                write!(f, "the fill is {ratio:.2}:1 at its worst on glass, below {min}:1 for a mark")
            }
            Self::FillInkTranslucent { alpha } => {
                write!(f, "a label ink on a data fill has alpha {alpha}; both are opaque, so the better of them is known on every fill")
            }
            Self::FillInksBelowGate { ratio, min } => {
                write!(f, "on the fill where the two label inks read alike, the better is {ratio:.2}:1, below {min}:1 for text")
            }
            Self::CanvasTranslucent { alpha } => {
                write!(f, "the backdrop canvas has alpha {alpha}; the panel is measured over an opaque canvas")
            }
            Self::AlphaOutOfRange { colour, alpha } => {
                write!(f, "{colour} has alpha {alpha}; an alpha is a number from 0 to 1")
            }
            Self::FloorOnTranslucent { role, on, alpha } => write!(
                f,
                "{}'s floor is measured on {}, which has alpha {alpha}; a floor is measured on an opaque colour",
                role.name(),
                on.name()
            ),
            Self::SeriesOutsideBand { slot, lightness } => {
                write!(f, "series slot {} has lightness {lightness:.3}, outside the band", slot + 1)
            }
            Self::SeriesBelowChroma { slot, chroma } => {
                write!(f, "series slot {} has chroma {chroma:.3}, below the floor and reads grey", slot + 1)
            }
            Self::NoSeriesSlot { slot, slots } => write!(f, "series slot {} is past the last of the {slots} slots", slot + 1),
            Self::SeriesTooClose { slots, vision, delta_e, min } => write!(
                f,
                "series slots {} and {} are {delta_e:.1} apart under {vision:?} vision, below {min}",
                slots.0 + 1,
                slots.1 + 1
            ),
        }
    }
}

impl std::error::Error for ThemeError {}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    inputs: ThemeInputs,
    colour: ColourRoles,
    series: Palette,
    sequential: Ramp,
    diverging: Ramp,
    report: GateReport,
    panel: Panel,
    mark_floor: f64,
    appearance: Appearance,
    tints: [[f32; 2]; GlassSurface::COUNT],
}

pub(crate) struct ModeDesign<'a> {
    pub sources: &'a [Source; ColourRole::COUNT],
    pub order: &'a [ColourRole],
    pub reference: ThemeInputs,
    pub series: &'a [Srgb8],
    pub sequential: &'a [Srgb8],
    pub sequential_keep: Keep,
    pub diverging: &'a [Srgb8],
    pub neutral_chroma_min: f64,
    pub contrast_range: (f64, f64),
    pub gate: &'a GateDesign,
    pub appearance: Appearance,
}

impl ModeDesign<'static> {
    pub(crate) fn live(mode: Mode) -> Self {
        if let Some(live) = crate::live::get() {
            return live.mode_design(mode);
        }
        let i = mode.index();
        Self {
            sources: &COLOUR_SOURCES[i],
            order: &RESOLVE_ORDER[i],
            reference: ThemeInputs::reference(mode),
            series: &SERIES[i],
            sequential: &SEQUENTIAL[i],
            sequential_keep: SEQUENTIAL_KEEP,
            diverging: &DIVERGING[i],
            neutral_chroma_min: NEUTRAL_CHROMA_MIN,
            contrast_range: CONTRAST_RANGE,
            gate: &GATE,
            appearance: Appearance::REFERENCE,
        }
    }
}

impl ModeDesign<'_> {
    pub(crate) fn reference_value(&self, role: ColourRole) -> Colour {
        let inputs = &self.reference;
        match self.sources[role as usize] {
            Source::Literal { srgb, alpha, .. } => Colour::new(srgb, alpha),
            Source::Input { input, alpha } => Colour::new(inputs.input(input), alpha.unwrap_or(1.0)),
            Source::Role { role, alpha } | Source::Floored { role, alpha, .. } => {
                let c = self.reference_value(role);
                alpha.map_or(c, |a| c.with_alpha(a))
            }
            Source::Ramp { ramp, step } => Colour::opaque(match ramp {
                RampKind::Sequential => self.sequential[step],
                RampKind::Diverging => self.diverging[step],
            }),
        }
    }
}

static DARK: LazyLock<Theme> = LazyLock::new(|| Theme::custom(ThemeInputs::DARK).expect("the dark theme passes its gate"));
static LIGHT: LazyLock<Theme> =
    LazyLock::new(|| Theme::custom(ThemeInputs::LIGHT).expect("the light theme passes its gate"));

impl Theme {
    pub fn dark() -> &'static Theme {
        crate::live::get().map_or(&DARK, |live| &live.built[0])
    }

    pub fn light() -> &'static Theme {
        crate::live::get().map_or(&LIGHT, |live| &live.built[1])
    }

    pub fn built_in(mode: Mode) -> &'static Theme {
        match mode {
            Mode::Dark => Self::dark(),
            Mode::Light => Self::light(),
        }
    }

    pub fn custom(inputs: ThemeInputs) -> Result<Theme, ThemeError> {
        Self::derive(inputs, &ModeDesign::live(inputs.mode))
    }

    pub fn overridden(inputs: ThemeInputs, overrides: &Overrides) -> Result<Theme, ThemeError> {
        Self::derive_with(inputs, overrides, &ModeDesign::live(inputs.mode))
    }

    pub(crate) fn derive(inputs: ThemeInputs, design: &ModeDesign) -> Result<Theme, ThemeError> {
        Self::derive_with(inputs, &Overrides::default(), design)
    }

    fn derive_with(inputs: ThemeInputs, overrides: &Overrides, design: &ModeDesign) -> Result<Theme, ThemeError> {
        let (min, max) = design.contrast_range;
        let contrast = f64::from(inputs.contrast);
        if !(contrast >= min && contrast <= max) {
            return Err(ThemeError::ContrastOutOfRange { contrast: inputs.contrast, min, max });
        }
        if let Some(&(slot, _)) = overrides.series.iter().find(|(slot, _)| *slot >= design.series.len()) {
            return Err(ThemeError::NoSeriesSlot { slot, slots: design.series.len() });
        }
        let derived = Derivation::new(inputs, design).overriding(overrides).run(design.order)?;
        let report = gate::check(&Gate::of(design.gate, &derived.colour, derived.series.colours(), inputs.mode))?;
        Ok(Theme { inputs, report, ..derived })
    }

    pub fn inputs(&self) -> &ThemeInputs {
        &self.inputs
    }

    pub fn mode(&self) -> Mode {
        self.inputs.mode
    }

    pub fn colour(&self) -> &ColourRoles {
        &self.colour
    }

    pub fn series(&self) -> &Palette {
        &self.series
    }

    pub fn sequential(&self) -> &Ramp {
        &self.sequential
    }

    pub fn diverging(&self) -> &Ramp {
        &self.diverging
    }

    pub fn ramp(&self, kind: RampKind) -> &Ramp {
        match kind {
            RampKind::Sequential => &self.sequential,
            RampKind::Diverging => &self.diverging,
        }
    }

    pub fn gate_report(&self) -> &GateReport {
        &self.report
    }

    pub fn appearance(&self) -> &Appearance {
        &self.appearance
    }

    pub fn with_smooth_numbers(mut self, enabled: bool) -> Self {
        self.appearance.smooth_numbers = enabled;
        self
    }

    pub fn with_raw_recorded(mut self, raw: bool) -> Self {
        self.appearance.raw_recorded = raw;
        self
    }

    pub fn with_centred(mut self, centred: bool) -> Self {
        self.appearance.centred = centred;
        self
    }

    pub fn with_saturation(mut self, saturation: f32) -> Self {
        self.appearance.saturation = saturation;
        self
    }

    pub(crate) fn tints(&self) -> [[f32; 2]; GlassSurface::COUNT] {
        self.tints
    }

    pub fn with_appearance(&self, appearance: &Appearance) -> Theme {
        self.with_appearance_in(&ModeDesign::live(self.mode()), appearance)
    }

    pub(crate) fn with_appearance_in(&self, view: &ModeDesign, appearance: &Appearance) -> Theme {
        let wanted = appearance.within();
        let mut theme = Theme { appearance: wanted, ..self.clone() };
        if wanted.same_glass(&self.appearance) {
            theme.appearance = Appearance { glass: self.appearance.glass, chrome_glass: self.appearance.chrome_glass, ..wanted };
            return theme;
        }
        match glaze(view, &self.colour, &self.tints, &self.series, &wanted) {
            Some(glazed) => {
                theme.panel = Panel::of(view.gate, |role| glazed.colour.get(role));
                theme.colour = glazed.colour;
                theme.report = glazed.report;
                theme.appearance = glazed.appearance;
            }
            None => theme.appearance = Appearance { glass: self.appearance.glass, chrome_glass: self.appearance.chrome_glass, ..wanted },
        }
        theme
    }

    pub fn mark_contrast(&self, fill: Colour) -> Result<f32, ThemeError> {
        gate::fill_contrast(&self.panel, self.mark_floor, fill)
    }
}

pub(crate) struct Derivation<'a> {
    inputs: ThemeInputs,
    design: &'a ModeDesign<'a>,
    resolved: [Option<Colour>; ColourRole::COUNT],
    sequential: Ramp,
    overrides: [Option<Colour>; ColourRole::COUNT],
    touched: [bool; ColourRole::COUNT],
    series: Vec<Srgb8>,
}

impl<'a> Derivation<'a> {
    pub(crate) fn new(inputs: ThemeInputs, design: &'a ModeDesign<'a>) -> Self {
        let mut this = Self { inputs, design, resolved: [None; ColourRole::COUNT], sequential: Ramp::new(design.sequential), overrides: [None; ColourRole::COUNT], touched: [false; ColourRole::COUNT], series: design.series.to_vec() };
        let steps: Vec<Srgb8> = design.sequential.iter().map(|&step| this.keep(step, design.sequential_keep)).collect();
        this.sequential = Ramp::new(&steps);
        this
    }

    pub(crate) fn overriding(mut self, overrides: &Overrides) -> Self {
        for role in ColourRole::ALL {
            self.overrides[role as usize] = overrides.colour(role);
        }
        for &(slot, colour) in &overrides.series {
            self.series[slot] = colour;
        }
        self
    }

    fn overridden(&self, role: ColourRole) -> bool {
        self.overrides[role as usize].is_some()
    }

    fn anchored_on(&self, role: ColourRole) -> Option<ColourRole> {
        match self.design.sources[role as usize] {
            Source::Role { role, .. } | Source::Floored { role, .. } => Some(role),
            Source::Literal { rule: Rule { keep: Keep::Offset(Anchor::Role(on)) | Keep::Hue(Anchor::Role(on)), .. }, .. } => Some(on),
            _ => None,
        }
    }

    pub(crate) fn run(mut self, order: &[ColourRole]) -> Result<Theme, ThemeError> {
        for &role in order {
            let colour = self.resolve(role)?;
            self.resolved[role as usize] = Some(colour);
            self.touched[role as usize] = self.overridden(role) || self.anchored_on(role).is_some_and(|on| self.touched[on as usize]);
        }
        let mut colours = self.resolved.map(|c| c.expect("every role resolves in order"));
        self.finish(order, &mut colours)?;
        for role in ColourRole::ALL {
            if let Source::Literal { rule: Rule { floor: Some(Floor { on: FloorOn::Role(on), .. }), .. }, .. } = self.design.sources[role as usize] {
                opaque_target(role, on, colours[on as usize])?;
            }
        }
        Ok(Theme {
            inputs: self.inputs,
            colour: ColourRoles::from_array(colours),
            series: Palette::new(self.series.iter().map(|&s| Colour::opaque(s)).collect()),
            sequential: self.sequential,
            diverging: Ramp::new(self.design.diverging),
            report: GateReport::default(),
            panel: Panel::of(self.design.gate, |role| colours[role as usize]),
            mark_floor: self.design.gate.marks,
            appearance: self.design.appearance,
            tints: self.design.gate.glass.map(|(tint, flat)| [colours[tint as usize].alpha, colours[flat as usize].alpha]),
        })
    }

    fn get(&self, role: ColourRole) -> Colour {
        self.resolved[role as usize].expect("a role resolves after what it depends on")
    }

    fn resolve(&self, role: ColourRole) -> Result<Colour, ThemeError> {
        if let Some(colour) = self.overrides[role as usize] {
            return Ok(colour);
        }
        Ok(match self.design.sources[role as usize] {
            Source::Input { input, alpha } => Colour::new(self.inputs.input(input), alpha.unwrap_or(1.0)),
            Source::Role { role, alpha } => {
                let c = self.get(role);
                alpha.map_or(c, |a| c.with_alpha(a))
            }
            Source::Floored { role: from, alpha, floor } => {
                let c = self.get(from);
                let a = alpha.unwrap_or(c.alpha);
                Colour::new(self.solve(role, c.srgb, a, floor)?, a)
            }
            Source::Ramp { ramp, step } => match ramp {
                RampKind::Sequential => self.sequential.steps()[step],
                RampKind::Diverging => Colour::opaque(self.design.diverging[step]),
            },
            Source::Literal { srgb, alpha, rule } => {
                let kept = self.keep(srgb, rule.keep);
                let solved = match rule.floor {
                    Some(floor) => self.solve(role, kept, alpha, floor)?,
                    None => kept,
                };
                Colour::new(solved, alpha)
            }
        })
    }

    fn keep(&self, literal: Srgb8, keep: Keep) -> Srgb8 {
        let (anchor, hue_only) = match keep {
            Keep::Fixed => return literal,
            Keep::Offset(anchor) => (anchor, false),
            Keep::Hue(anchor) => (anchor, true),
        };
        let now = self.anchor(anchor, true);
        let then = self.anchor(anchor, false);
        if now == then {
            return literal;
        }
        let lit = literal.oklch();
        let turned = (now.h + lit.h - then.h).rem_euclid(360.0);
        let lch = if hue_only {
            Oklch { l: lit.l, c: lit.c, h: turned }
        } else {
            Oklch { l: (now.l + lit.l - then.l).clamp(0.0, 1.0), c: (now.c + lit.c - then.c).max(0.0), h: turned }
        };
        lch.srgb()
    }

    fn anchor(&self, anchor: Anchor, now: bool) -> Oklch {
        let inputs = if now { &self.inputs } else { &self.design.reference };
        let reference = inputs == &self.design.reference;
        match anchor {
            Anchor::Input(input) => inputs.input(input).oklch(),
            Anchor::Neutral => {
                let canvas = inputs.canvas.oklch();
                let hue = if canvas.c < self.design.neutral_chroma_min { inputs.accent.oklch().h } else { canvas.h };
                Oklch { h: hue, ..canvas }
            }
            Anchor::Role(role) if reference && !(now && self.touched[role as usize]) => self.design.reference_value(role).srgb.oklch(),
            Anchor::Role(role) => self.get(role).srgb.oklch(),
        }
    }

    fn solve(&self, role: ColourRole, start: Srgb8, alpha: f32, floor: Floor) -> Result<Srgb8, ThemeError> {
        self.solve_on(role, start, alpha, floor, |r| self.get(r))
    }

    fn solve_on(&self, role: ColourRole, start: Srgb8, alpha: f32, floor: Floor, get: impl Fn(ColourRole) -> Colour) -> Result<Srgb8, ThemeError> {
        let panels;
        let point;
        let (against, target) = match floor.on {
            FloorOn::Calm => {
                point = [[gate::calm(self.design.gate, &get); 2]];
                (Against::new(&point), FloorTarget::CalmPanel)
            }
            FloorOn::Panels => {
                panels = PanelSurfaces::over(&Panel::of(self.design.gate, &get))?;
                (panels.all(), FloorTarget::EveryPanel)
            }
            FloorOn::Role(on) => {
                opaque_target(role, on, get(on))?;
                point = [[get(on).srgb.encoded(); 2]];
                (Against::new(&point), FloorTarget::Role(on))
            }
        };
        let lighter = match floor.on {
            FloorOn::Role(on) => get(on).srgb.oklch().l < start.oklch().l,
            _ => self.inputs.mode == Mode::Dark,
        };
        solve_lightness(start, alpha, against, floor.ratio, lighter).ok_or(ThemeError::FloorUnreachable {
            role,
            ratio: floor.ratio as f32,
            on: target,
        })
    }

    fn finish(&self, order: &[ColourRole], colours: &mut [Colour; ColourRole::COUNT]) -> Result<(), ThemeError> {
        let range = self.design.contrast_range;
        let (at, reference) = (position(self.inputs.contrast, range), position(self.design.reference.contrast, range));
        let away = at != reference;
        let along = |ends: Ends, keep: Keep, middle: Colour| {
            let kept = |c: Colour| Colour::new(self.keep(c.srgb, keep), c.alpha);
            if at < reference { blend(kept(ends.soft), middle, at / reference) } else { blend(middle, kept(ends.strong), (at - reference) / (1.0 - reference)) }
        };
        let realias = |colours: &mut [Colour; ColourRole::COUNT]| {
            for &role in order {
                if self.overridden(role) {
                    continue;
                }
                if let Source::Role { role: from, alpha } = self.design.sources[role as usize] {
                    let c = colours[from as usize];
                    colours[role as usize] = alpha.map_or(c, |a| c.with_alpha(a));
                }
            }
        };
        if away {
            for &role in order.iter().filter(|&&role| !self.overridden(role)) {
                if let Source::Literal { rule: Rule { keep, floor: None, contrast: Some(ends) }, .. } = self.design.sources[role as usize] {
                    colours[role as usize] = along(ends, keep, colours[role as usize]);
                }
            }
            realias(colours);
        }
        for &role in order.iter().filter(|&&role| !self.overridden(role)) {
            let (c, ends, floor) = match self.design.sources[role as usize] {
                Source::Literal { rule: Rule { keep, floor: Some(floor), contrast }, .. } => (colours[role as usize], contrast.map(|ends| (ends, keep)), floor),
                Source::Floored { role: from, alpha, floor } => {
                    let base = if away {
                        let base = colours[from as usize];
                        alpha.map_or(base, |a| base.with_alpha(a))
                    } else {
                        colours[role as usize]
                    };
                    (base, None, floor)
                }
                _ => continue,
            };
            let start = match ends {
                Some((ends, keep)) if away => along(ends, keep, c),
                _ if away => Colour::new(self.solve_on(role, c.srgb, c.alpha, floor, |r| colours[r as usize])?, c.alpha),
                _ => c,
            };
            let solved = self.refloor(role, start.srgb, start.alpha, floor, colours)?;
            colours[role as usize] = Colour::new(solved, start.alpha);
            realias(colours);
        }
        Ok(())
    }

    fn drawn_as(&self, ink: ColourRole, role: ColourRole, alpha: f32) -> Option<f32> {
        let (mut at, mut own) = (ink, None);
        while at != role {
            let Source::Role { role: from, alpha } = self.design.sources[at as usize] else { return None };
            own = own.or(alpha);
            at = from;
        }
        Some(own.unwrap_or(alpha))
    }

    fn refloor(&self, role: ColourRole, start: Srgb8, alpha: f32, floor: Floor, colours: &[Colour; ColourRole::COUNT]) -> Result<Srgb8, ThemeError> {
        if let FloorOn::Role(on) = floor.on {
            let target = colours[on as usize];
            opaque_target(role, on, target)?;
            let point = [[target.srgb.encoded(); 2]];
            let lighter = target.srgb.oklch().l < start.oklch().l;
            return solve_lightness(start, alpha, Against::new(&point), floor.ratio, lighter).ok_or(ThemeError::FloorUnreachable {
                role,
                ratio: floor.ratio as f32,
                on: FloorTarget::Role(on),
            });
        }
        let panels = gate::Ground::all().map(|ground| Panel::on(self.design.gate, ground, |r| colours[r as usize]));
        let text = self.design.gate.text;
        let mut measured: Vec<(f32, f64, gate::Ground, Vec<Colour>)> = vec![(alpha, text, gate::Ground::PANEL, Vec::new())];
        for p in self.design.gate.pairings.iter().filter(|p| p.text) {
            let PairingInk::Role(ink) = p.ink else { continue };
            let Some(drawn) = self.drawn_as(ink, role, alpha) else { continue };
            let floor = self.design.gate.pending.iter().find(|(name, _)| *name == p.name).map_or(text, |&(_, at)| at);
            for &(ground, bands) in p.on {
                let bands = bands.iter().map(|&(r, o)| colours[r as usize].with_alpha(colours[r as usize].alpha * o)).collect();
                measured.push((drawn * p.opacity, floor, ground, bands));
            }
        }
        let grounds = gate::Grounds::over(&panels, measured.iter().map(|&(_, _, ground, _)| ground))?;
        let layered: Vec<(f32, f64, gate::Layered)> = measured.iter().map(|(a, floor, ground, bands)| (*a, *floor, grounds.get(*ground).under(bands))).collect();
        let cleared = |c: Srgb8| layered.iter().map(|(a, floor, l)| l.all().worst(Colour::new(c, *a)) / floor).fold(f64::MAX, f64::min);
        solve_by(start, cleared, 1.0, self.inputs.mode == Mode::Dark).ok_or(ThemeError::FloorUnreachable {
            role,
            ratio: self.design.gate.text as f32,
            on: FloorTarget::EveryPanel,
        })
    }
}

pub(crate) fn position(contrast: f32, (lo, hi): (f64, f64)) -> f64 {
    if hi > lo { ((f64::from(contrast) - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 1.0 }
}

fn opaque_target(role: ColourRole, on: ColourRole, target: Colour) -> Result<(), ThemeError> {
    if target.alpha == 1.0 { Ok(()) } else { Err(ThemeError::FloorOnTranslucent { role, on, alpha: target.alpha }) }
}

pub(crate) fn solve_lightness(start: Srgb8, alpha: f32, against: Against, ratio: f64, lighter: bool) -> Option<Srgb8> {
    solve_by(start, |c: Srgb8| against.worst(Colour::new(c, alpha)), ratio, lighter)
}

pub(crate) const MARK_STEPS: u32 = 12;

pub(crate) fn solve_mark(start: Srgb8, against: Against, ratio: f64, lighter: bool) -> Option<Srgb8> {
    solve_in(start, |c: Srgb8| against.worst(Colour::opaque(c)), ratio, lighter, MARK_STEPS)
}

fn solve_by(start: Srgb8, worst: impl Fn(Srgb8) -> f64, ratio: f64, lighter: bool) -> Option<Srgb8> {
    solve_in(start, worst, ratio, lighter, 48)
}

fn solve_in(start: Srgb8, worst: impl Fn(Srgb8) -> f64, ratio: f64, lighter: bool, steps: u32) -> Option<Srgb8> {
    if worst(start) >= ratio {
        return Some(start);
    }
    let lch = start.oklch();
    let at = |l: f64| Oklch { l, ..lch }.srgb();
    [lighter, !lighter].into_iter().find_map(|up| {
        let (mut fail, mut pass) = (lch.l, if up { 1.0 } else { 0.0 });
        if worst(at(pass)) < ratio {
            return None;
        }
        for _ in 0..steps {
            let mid = (fail + pass) / 2.0;
            if worst(at(mid)) >= ratio {
                pass = mid;
            } else {
                fail = mid;
            }
        }
        Some(at(pass))
    })
}
