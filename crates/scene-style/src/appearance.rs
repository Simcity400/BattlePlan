use std::ops::RangeInclusive;

use crate::gate::{self, Gate, GateReport};
use crate::generated::{
    BUILT_IN_THEMES, BlurRole, Blurs, CHART_MOTION_SETTING, CHROME_GLASS_SETTING, ColourRole, ColourRoles, FLOATING_OPACITY, Followers,
    GLASS_SETTING, GlassSurface, MotionRole, Motions, Radii,
};
use crate::library::{BackdropStyle, Corners, PanelStyle, Pattern, ThemeStyle};
use crate::glass::FloatingSurface;
use crate::scale::Scale;
use crate::motion::Motion;
use crate::palette::Palette;
use crate::theme::ModeDesign;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChartMotion {
    Snappy,
    Smooth,
    Cinematic,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    pub glass: f32,
    pub chrome_glass: f32,
    pub opacity: [u8; FloatingSurface::ALL.len()],
    pub corners: Corners,
    pub panels: PanelStyle,
    pub backdrop: BackdropStyle,
    pub pattern: Pattern,
    pub chart_motion: ChartMotion,
    pub smooth_numbers: bool,
    pub raw_recorded: bool,
    pub centred: bool,
    pub saturation: f32,
}

impl Appearance {
    pub const REFERENCE: Self = Self::of(&BUILT_IN_THEMES[0].style, ChartMotion::Smooth);
    pub const GLASS: RangeInclusive<f32> = RangeInclusive::new(GLASS_SETTING.min, GLASS_SETTING.max);
    pub(crate) const CHROME_GLASS: RangeInclusive<f32> = RangeInclusive::new(CHROME_GLASS_SETTING.min, CHROME_GLASS_SETTING.max);
    pub const OPACITY: RangeInclusive<u8> = 50..=100;
    pub const SATURATION: RangeInclusive<f32> = 0.5..=2.0;

    pub fn reference() -> Self {
        crate::live::get().map_or(Self::REFERENCE, |live| live.appearance)
    }

    pub const fn of(style: &ThemeStyle, chart_motion: ChartMotion) -> Self {
        Self {
            glass: style.glass,
            chrome_glass: chrome_follows(style.glass),
            opacity: FLOATING_OPACITY,
            corners: style.corners,
            panels: style.panels,
            backdrop: style.backdrop,
            pattern: style.pattern,
            chart_motion,
            smooth_numbers: true,
            raw_recorded: false,
            centred: true,
            saturation: 1.0,
        }
    }

    pub(crate) fn within(&self) -> Self {
        let within = |value: f32, reference: f32, range: RangeInclusive<f32>| {
            if value.is_nan() { reference } else { value.clamp(*range.start(), *range.end()) }
        };
        Self {
            glass: within(self.glass, GLASS_SETTING.reference, Self::GLASS),
            chrome_glass: within(self.chrome_glass, CHROME_GLASS_SETTING.reference, Self::CHROME_GLASS),
            opacity: self.opacity.map(|value| value.clamp(*Self::OPACITY.start(), *Self::OPACITY.end())),
            corners: self.corners.within(),
            saturation: within(self.saturation, 1.0, Self::SATURATION),
            ..*self
        }
    }

    pub(crate) fn motions(&self, base: Motions) -> Motions {
        let setting = &CHART_MOTION_SETTING;
        base.map(|role, motion| if setting.roles.contains(&role) { Motion { duration_ms: setting.ms(self.chart_motion, motion.duration_ms), ..motion } } else { motion })
    }

    pub(crate) fn followers(&self, base: Followers) -> Followers {
        base.scaled(|value| CHART_MOTION_SETTING.ms(self.chart_motion, value))
    }

    pub(crate) fn radii(&self, scale: Scale) -> Radii {
        self.corners.at(scale)
    }

    pub(crate) fn blurs(&self, base: Blurs) -> Blurs {
        base.map(|role, blur| match blurred_by(role) {
            Some(follows) => follows.setting.blur(blur, (follows.get)(self)),
            None => blur,
        })
    }

    pub(crate) fn same_glass(&self, other: &Self) -> bool {
        FOLLOWS.iter().all(|follows| (follows.get)(self) == (follows.get)(other))
    }
}

const fn chrome_follows(glass: f32) -> f32 {
    let (g, c) = (&GLASS_SETTING, &CHROME_GLASS_SETTING);
    if glass <= g.reference {
        c.min + (glass - g.min) * (c.reference - c.min) / (g.reference - g.min)
    } else {
        c.reference + (glass - g.reference) * (c.max - c.reference) / (g.max - g.reference)
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Self::REFERENCE
    }
}

pub(crate) struct GlassSetting {
    pub reference: f32,
    pub min: f32,
    pub max: f32,
    pub blur_offset: f32,
    pub surfaces: &'static [GlassSurface],
}

pub(crate) struct ChartMotionSetting {
    pub snappy_ms: u32,
    pub smooth_ms: u32,
    pub cinematic_ms: u32,
    pub roles: &'static [MotionRole],
}

impl ChartMotionSetting {
    fn ms(&self, choice: ChartMotion, ms: u32) -> u32 {
        let feel = match choice {
            ChartMotion::Snappy => self.snappy_ms,
            ChartMotion::Smooth => return ms,
            ChartMotion::Cinematic => self.cinematic_ms,
        };
        let (smooth, feel) = (u64::from(self.smooth_ms), u64::from(feel));
        u32::try_from((u64::from(ms) * feel + smooth / 2) / smooth).unwrap_or(u32::MAX)
    }
}

pub(crate) struct CornersSetting {
    pub reference: f32,
    pub min: f32,
    pub max: f32,
    pub role_max: f32,
}

impl GlassSetting {
    fn alpha(&self, design: f32, value: f32) -> f32 {
        if value >= self.max {
            1.0
        } else if value <= self.reference {
            design * (value / self.reference)
        } else {
            design + (1.0 - design) * ((value - self.reference) / (self.max - self.reference))
        }
    }

    fn blur(&self, design: f32, value: f32) -> f32 {
        if value >= self.max {
            return 0.0;
        }
        design * ((self.blur_offset + (self.max - value)) / (self.blur_offset + (self.max - self.reference)))
    }
}

struct Follows {
    setting: &'static GlassSetting,
    get: fn(&Appearance) -> f32,
    set: fn(&mut Appearance, f32),
}

const FOLLOWS: [Follows; 2] = [
    Follows { setting: &GLASS_SETTING, get: |a| a.glass, set: |a, v| a.glass = v },
    Follows { setting: &CHROME_GLASS_SETTING, get: |a| a.chrome_glass, set: |a, v| a.chrome_glass = v },
];

fn follows(surface: GlassSurface) -> Option<&'static Follows> {
    FOLLOWS.iter().find(|follows| follows.setting.surfaces.contains(&surface))
}

fn blurred_by(role: BlurRole) -> Option<&'static Follows> {
    GlassSurface::ALL.into_iter().filter(|surface| surface.spec().blur == role).find_map(follows)
}

fn glazed(view: &ModeDesign, colours: &ColourRoles, tints: &[[f32; 2]; GlassSurface::COUNT], appearance: &Appearance) -> ColourRoles {
    let mut out = ColourRole::ALL.map(|role| colours.get(role));
    for surface in GlassSurface::ALL {
        let Some(follows) = follows(surface) else { continue };
        let (tint, flat) = view.gate.glass[surface as usize];
        for (role, kept) in [tint, flat].into_iter().zip(tints[surface as usize]) {
            let alpha = follows.setting.alpha(kept, (follows.get)(appearance));
            out[role as usize] = out[role as usize].with_alpha(alpha);
        }
    }
    ColourRoles::from_array(out)
}

const FIT_STEPS: u32 = 24;

pub(crate) struct Glazed {
    pub appearance: Appearance,
    pub colour: ColourRoles,
    pub report: GateReport,
}

pub(crate) fn glaze(view: &ModeDesign, colours: &ColourRoles, tints: &[[f32; 2]; GlassSurface::COUNT], series: &Palette, wanted: &Appearance) -> Option<Glazed> {
    let wanted = wanted.within();
    let mode = view.reference.mode;
    let check = |appearance: &Appearance| {
        let colour = glazed(view, colours, tints, appearance);
        gate::check(&Gate::of(view.gate, &colour, series.colours(), mode)).ok().map(|report| (colour, report))
    };
    if let Some((colour, report)) = check(&wanted) {
        return Some(Glazed { appearance: wanted, colour, report });
    }
    let mut reference = wanted;
    for follows in &FOLLOWS {
        (follows.set)(&mut reference, follows.setting.reference);
    }
    let nearest = |from: f32, to: f32, at: &dyn Fn(f32) -> Appearance| {
        let (mut pass, mut fail) = (from, to);
        for _ in 0..FIT_STEPS {
            let mid = f32::midpoint(pass, fail);
            if check(&at(mid)).is_some() {
                pass = mid;
            } else {
                fail = mid;
            }
        }
        pass
    };
    let mut held = reference;
    for follows in &FOLLOWS {
        let (from, to) = ((follows.get)(&reference), (follows.get)(&wanted));
        let alone = |value: f32| {
            let mut trial = reference;
            (follows.set)(&mut trial, value);
            trial
        };
        let value = if from == to || check(&alone(to)).is_some() { to } else { nearest(from, to, &alone) };
        (follows.set)(&mut held, value);
    }
    if check(&held).is_none() {
        let toward = |t: f32| {
            let mut trial = reference;
            for follows in &FOLLOWS {
                let (from, to) = ((follows.get)(&reference), (follows.get)(&held));
                (follows.set)(&mut trial, from + (to - from) * t);
            }
            trial
        };
        held = toward(nearest(0.0, 1.0, &toward));
    }
    let (colour, report) = check(&held)?;
    Some(Glazed { appearance: held, colour, report })
}
