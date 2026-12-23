use scene_style::{Follower, Spring};

pub fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AxisRules {
    pub settle: f32,
    pub grow: f32,
    pub shrink_ratio: f32,
    pub shrink_delay: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct AxisFollower {
    shown: Follower,
    below_for: f32,
    shrinking: bool,
}

impl AxisFollower {
    pub fn at(value: f32) -> Self {
        Self { shown: Follower { position: value, velocity: 0.0 }, below_for: 0.0, shrinking: false }
    }

    pub fn value(&self) -> f32 {
        self.shown.position
    }

    pub fn step(&mut self, target: f32, data_max: f32, rules: &AxisRules, dt: f32) -> f32 {
        let shown = self.shown.position;
        let follow = |f: Follower, settle: f32| Spring::settling_in(settle).step(f, target, dt);
        if target >= shown {
            self.below_for = 0.0;
            self.shrinking = false;
            self.shown = follow(self.shown, rules.settle * rules.grow);
        } else if self.shrinking {
            self.shown = follow(self.shown, rules.settle);
        } else if shown - target >= rules.shrink_ratio * shown.abs() {
            self.below_for += dt;
            if self.below_for >= rules.shrink_delay {
                self.shrinking = true;
                self.shown = follow(self.shown, rules.settle);
            } else {
                self.shown.velocity = 0.0;
            }
        } else {
            self.below_for = 0.0;
            self.shown.velocity = 0.0;
        }
        if !self.shown.position.is_finite() || !self.shown.velocity.is_finite() {
            self.shown = Follower { position: target, velocity: 0.0 };
        }
        if self.shown.position < data_max {
            self.shown.position = data_max;
            self.shown.velocity = self.shown.velocity.max(0.0);
        }
        self.shown.position
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct DomainFollower {
    lo: AxisFollower,
    hi: AxisFollower,
}

impl DomainFollower {
    pub fn at(lo: f32, hi: f32) -> Self {
        Self { lo: AxisFollower::at(-lo), hi: AxisFollower::at(hi) }
    }

    pub fn value(&self) -> (f32, f32) {
        (-self.lo.value(), self.hi.value())
    }

    pub fn step(&mut self, target: (f32, f32), data: (f32, f32), rules: &AxisRules, dt: f32) -> (f32, f32) {
        let lo = -self.lo.step(-target.0, -data.0, rules, dt);
        let hi = self.hi.step(target.1, data.1, rules, dt);
        (lo, hi)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Decimal {
    pub units: i128,
    pub scale: u8,
}

impl Decimal {
    pub const ZERO: Decimal = Decimal { units: 0, scale: 0 };

    pub fn to_f64(self) -> f64 {
        self.units as f64 / 10f64.powi(i32::from(self.scale))
    }

    fn times(self, n: i128) -> Option<Decimal> {
        Some(Decimal { units: self.units.checked_mul(n)?, scale: self.scale })
    }
}

const TICK_BUDGET: u32 = 1000;

pub(crate) fn nice_step(span: f64, count: u32, whole: bool) -> Option<Decimal> {
    if span.is_nan() || span.is_infinite() {
        return None;
    }
    if span <= 0.0 {
        return Some(Decimal { units: 1, scale: 0 });
    }
    let raw = span / f64::from(count.clamp(1, TICK_BUDGET - 1));
    let mut exp = raw.log10().floor() as i32;
    let fraction = raw / 10f64.powi(exp);
    let (units, shift) = if fraction <= 1.0 + 1e-9 {
        (1, 0)
    } else if fraction <= 2.0 + 1e-9 {
        (2, 0)
    } else if fraction <= 2.5 + 1e-9 {
        (25, 1)
    } else if fraction <= 5.0 + 1e-9 {
        (5, 0)
    } else {
        exp += 1;
        (1, 0)
    };
    if whole && exp - shift < 0 {
        return if exp < 0 { Some(Decimal { units: 1, scale: 0 }) } else { decimal(5, exp) };
    }
    decimal(units, exp - shift)
}

fn decimal(units: i128, exp: i32) -> Option<Decimal> {
    if exp >= 0 {
        let power = 10i128.checked_pow(u32::try_from(exp).ok()?)?;
        Some(Decimal { units: units.checked_mul(power)?, scale: 0 })
    } else {
        Some(Decimal { units, scale: u8::try_from(-exp).ok()? })
    }
}

pub fn ticks(lo: f64, hi: f64, count: u32, whole: bool) -> Vec<Decimal> {
    if !(hi > lo) || !lo.is_finite() || !hi.is_finite() {
        return Vec::new();
    }
    let Some(step) = nice_step(hi - lo, count, whole) else { return Vec::new() };
    let size = step.to_f64();
    let first = ((lo / size).floor() as i128).saturating_sub(1).max(i128::MIN / step.units);
    let last = ((hi / size).ceil() as i128).saturating_add(1).min(i128::MAX / step.units);
    let mut out = Vec::new();
    let mut i = first;
    while i <= last && out.len() < TICK_BUDGET as usize {
        let Some(tick) = step.times(i) else { break };
        let value = tick.to_f64();
        if value > hi {
            break;
        }
        if value >= lo {
            out.push(tick);
        }
        i += 1;
    }
    out
}

pub fn nice_ceiling(max: f64, count: u32, whole: bool) -> f64 {
    if !(max > 0.0) || !max.is_finite() {
        return max;
    }
    let Some(step) = nice_step(max, count, whole) else { return max };
    let size = step.to_f64();
    let at = |k: i128| step.times(k).map_or(k as f64 * size, Decimal::to_f64);
    let mut k = ((max / size).ceil() as i128).max(1);
    while k > 1 && at(k - 1) >= max {
        k -= 1;
    }
    while at(k) < max {
        k += 1;
    }
    at(k)
}
