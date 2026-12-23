use crate::colour::{Colour, Oklab, Srgb8};
use crate::generated::SERIES;

pub const SERIES_SLOTS: usize = SERIES[0].len();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RampKind {
    Sequential,
    Diverging,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vision {
    Normal,
    Protan,
    Deutan,
}

const PROTAN: [[f64; 3]; 3] =
    [[0.152_286, 1.052_583, -0.204_868], [0.114_503, 0.786_281, 0.099_216], [-0.003_882, -0.048_116, 1.051_998]];
const DEUTAN: [[f64; 3]; 3] =
    [[0.367_322, 0.860_646, -0.227_968], [0.280_085, 0.672_501, 0.047_413], [-0.011_820, 0.042_940, 0.968_881]];

fn seen(srgb: Srgb8, vision: Vision) -> Oklab {
    let linear = srgb.linear64();
    let m = match vision {
        Vision::Normal => return Oklab::from_linear(linear),
        Vision::Protan => PROTAN,
        Vision::Deutan => DEUTAN,
    };
    Oklab::from_linear(m.map(|row| (row[0] * linear[0] + row[1] * linear[1] + row[2] * linear[2]).clamp(0.0, 1.0)))
}

pub(crate) fn distance(a: Srgb8, b: Srgb8, vision: Vision) -> f64 {
    100.0 * seen(a, vision).distance(seen(b, vision))
}

pub fn delta_e(a: Srgb8, b: Srgb8, vision: Vision) -> f32 {
    distance(a, b, vision) as f32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen(Oklab);

impl Seen {
    pub fn of(srgb: Srgb8) -> Self {
        Self(seen(srgb, Vision::Normal))
    }

    pub fn apart(self, other: Self) -> bool {
        100.0 * self.0.distance(other.0) >= crate::generated::GATE.series_apart
    }
}

#[derive(Clone, Debug)]
pub struct Palette {
    slots: Vec<Colour>,
    seen: Vec<Seen>,
    apart: Vec<bool>,
}

impl PartialEq for Palette {
    fn eq(&self, other: &Self) -> bool {
        self.slots == other.slots
    }
}

impl Palette {
    pub(crate) fn new(slots: Vec<Colour>) -> Self {
        let seen: Vec<Seen> = slots.iter().map(|slot| Seen::of(slot.srgb)).collect();
        let apart = seen.iter().flat_map(|&a| seen.iter().map(move |&b| a.apart(b))).collect();
        Self { slots, seen, apart }
    }

    pub fn saturated(&self, scale: f32) -> Self {
        Self::new(self.slots.iter().map(|slot| Colour::new(slot.srgb.with_chroma(scale), slot.alpha)).collect())
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn slot(&self, index: usize) -> Option<Colour> {
        self.slots.get(index).copied()
    }

    pub fn colours(&self) -> &[Colour] {
        &self.slots
    }

    pub fn set_slot(&mut self, index: usize, colour: Colour) {
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = colour;
            *self = Self::new(std::mem::take(&mut self.slots));
        }
    }

    pub fn delta_e(&self, i: usize, j: usize, vision: Vision) -> f32 {
        self.distance(i, j, vision) as f32
    }

    pub(crate) fn distance(&self, i: usize, j: usize, vision: Vision) -> f64 {
        distance(self.slots[i].srgb, self.slots[j].srgb, vision)
    }

    pub fn apart(&self, i: usize, j: usize) -> bool {
        self.apart[i * self.slots.len() + j]
    }

    pub fn apart_from(&self, i: usize, colour: Seen) -> bool {
        self.seen[i].apart(colour)
    }

    pub fn of(mode: crate::theme::Mode, own: impl IntoIterator<Item = (usize, Srgb8)>) -> Self {
        let mut slots: Vec<Colour> = crate::theme::ModeDesign::live(mode).series.iter().copied().map(Colour::opaque).collect();
        for (slot, colour) in own {
            if let Some(held) = slots.get_mut(slot) {
                *held = Colour::opaque(colour);
            }
        }
        Self::new(slots)
    }

    pub fn colour_blind_safe(&self) -> bool {
        crate::gate::neighbours_apart(&self.slots, crate::generated::GATE.cvd_target, crate::generated::GATE.normal_floor).is_ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ramp {
    steps: Vec<Colour>,
    lab: Vec<Oklab>,
}

impl Ramp {
    pub(crate) fn new(steps: &[Srgb8]) -> Self {
        assert!(steps.len() >= 2, "a ramp has at least two steps");
        Self { steps: steps.iter().copied().map(Colour::opaque).collect(), lab: steps.iter().copied().map(Srgb8::oklab).collect() }
    }

    pub fn saturated(&self, scale: f32) -> Self {
        let steps: Vec<Srgb8> = self.steps.iter().map(|step| step.srgb.with_chroma(scale)).collect();
        Self::new(&steps)
    }

    pub fn steps(&self) -> &[Colour] {
        &self.steps
    }

    pub fn at(&self, t: f32) -> Colour {
        let last = self.steps.len() - 1;
        let x = f64::from(if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) }) * last as f64;
        let i = (x.floor() as usize).min(last - 1);
        Colour::from_oklab(self.lab[i].mix(self.lab[i + 1], x - i as f64), 1.0)
    }

}
