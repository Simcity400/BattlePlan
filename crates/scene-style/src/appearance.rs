use std::ops::RangeInclusive;

use crate::gate::{self, Gate, GateReport};
use crate::generated::{
    BlurRole, Blurs, CHROME_GLASS_SETTING, ColourRole, ColourRoles, GATE, GLASS_SETTING, GlassSurface, RADIUS_SETTING,
    Radii, RadiusRole,
};
use crate::palette::Palette;
use crate::theme::{Mode, ModeDesign};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    pub glass: f32,
    pub chrome_glass: f32,
    pub radius: f32,
}

impl Appearance {
    pub const REFERENCE: Self =
        Self { glass: GLASS_SETTING.reference, chrome_glass: CHROME_GLASS_SETTING.reference, radius: RADIUS_SETTING.reference };
    pub const GLASS: RangeInclusive<f32> = RangeInclusive::new(GLASS_SETTING.min, GLASS_SETTING.max);
    pub const CHROME_GLASS: RangeInclusive<f32> = RangeInclusive::new(CHROME_GLASS_SETTING.min, CHROME_GLASS_SETTING.max);
    pub const RADIUS: RangeInclusive<f32> = RangeInclusive::new(RADIUS_SETTING.min, RADIUS_SETTING.max);

    pub(crate) fn within(&self) -> Self {
        let within = |value: f32, reference: f32, range: RangeInclusive<f32>| {
            if value.is_nan() { reference } else { value.clamp(*range.start(), *range.end()) }
        };
        Self {
            glass: within(self.glass, GLASS_SETTING.reference, Self::GLASS),
            chrome_glass: within(self.chrome_glass, CHROME_GLASS_SETTING.reference, Self::CHROME_GLASS),
            radius: within(self.radius, RADIUS_SETTING.reference, Self::RADIUS),
        }
    }

    pub(crate) fn radii(&self, base: Radii) -> Radii {
        if self.radius == RADIUS_SETTING.reference {
            return base;
        }
        let factor = self.radius / RADIUS_SETTING.reference;
        base.map(|role, r| if RADIUS_SETTING.kept.contains(&role) { r } else { r * factor })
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

pub(crate) struct RadiusSetting {
    pub reference: f32,
    pub min: f32,
    pub max: f32,
    pub kept: &'static [RadiusRole],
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

fn glazed(colours: &ColourRoles, mode: Mode, appearance: &Appearance) -> ColourRoles {
    let design = ModeDesign::live(mode);
    let mut out = ColourRole::ALL.map(|role| colours.get(role));
    for surface in GlassSurface::ALL {
        let Some(follows) = follows(surface) else { continue };
        let spec = surface.spec();
        for role in [spec.tint, spec.flat_tint] {
            let alpha = follows.setting.alpha(design.reference_value(role).alpha, (follows.get)(appearance));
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

pub(crate) fn glaze(colours: &ColourRoles, series: &Palette, mode: Mode, wanted: &Appearance) -> Option<Glazed> {
    let wanted = wanted.within();
    let check = |appearance: &Appearance| {
        let colour = glazed(colours, mode, appearance);
        gate::check(&Gate::of(&GATE, &colour, series.colours(), mode)).ok().map(|report| (colour, report))
    };
    let mut held = wanted;
    for follows in &FOLLOWS {
        (follows.set)(&mut held, follows.setting.reference);
    }
    for follows in &FOLLOWS {
        let (from, to) = ((follows.get)(&held), (follows.get)(&wanted));
        let mut trial = held;
        (follows.set)(&mut trial, to);
        if from == to || check(&trial).is_some() {
            held = trial;
            continue;
        }
        let (mut pass, mut fail) = (from, to);
        for _ in 0..FIT_STEPS {
            let mid = f32::midpoint(pass, fail);
            (follows.set)(&mut trial, mid);
            if check(&trial).is_some() {
                pass = mid;
            } else {
                fail = mid;
            }
        }
        (follows.set)(&mut held, pass);
    }
    let (colour, report) = check(&held)?;
    Some(Glazed { appearance: held, colour, report })
}
