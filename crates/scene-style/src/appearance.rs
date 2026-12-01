use std::ops::RangeInclusive;

use crate::gate::{self, Gate, GateDesign, GateReport};
use crate::generated::{
    AxisFollower, BlurRole, Blurs, CHART_MOTION_SETTING, CHROME_GLASS_SETTING, ColourRole, ColourRoles, Followers, GATE,
    GLASS_SETTING, GlassSurface, MotionRole, Motions, RADIUS_SETTING, Radii, RadiusRole, RankFollower,
};
use crate::motion::Motion;
use crate::palette::Palette;
use crate::theme::{Mode, ModeDesign};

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
    pub radius: f32,
    pub chart_motion: ChartMotion,
}

impl Appearance {
    pub const REFERENCE: Self = Self {
        glass: GLASS_SETTING.reference,
        chrome_glass: CHROME_GLASS_SETTING.reference,
        radius: RADIUS_SETTING.reference,
        chart_motion: ChartMotion::Smooth,
    };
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
            chart_motion: self.chart_motion,
        }
    }

    pub(crate) fn motions(&self, base: Motions) -> Motions {
        let setting = &CHART_MOTION_SETTING;
        base.map(|role, motion| if setting.roles.contains(&role) { Motion { duration_ms: setting.ms(self.chart_motion, motion.duration_ms), ..motion } } else { motion })
    }

    pub(crate) fn followers(&self, base: Followers) -> Followers {
        let ms = |value| CHART_MOTION_SETTING.ms(self.chart_motion, value);
        let (rank, axis) = (base.rank_follower, base.axis_follower);
        Followers {
            rank_follower: RankFollower { min_ms: ms(rank.min_ms), max_ms: ms(rank.max_ms), ..rank },
            axis_follower: AxisFollower { shrink_delay_ms: ms(axis.shrink_delay_ms), ..axis },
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

pub(crate) fn glaze(design: &GateDesign, colours: &ColourRoles, series: &Palette, mode: Mode, wanted: &Appearance) -> Option<Glazed> {
    let wanted = wanted.within();
    let check = |appearance: &Appearance| {
        let colour = glazed(colours, mode, appearance);
        gate::check(&Gate::of(design, &colour, series.colours(), mode)).ok().map(|report| (colour, report))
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
