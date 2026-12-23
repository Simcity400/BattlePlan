use crate::generated::SPRING_OMEGA_SETTLE;

pub(crate) fn omega_settle() -> f32 {
    crate::live::get().map_or(SPRING_OMEGA_SETTLE, |live| live.spring)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl CubicBezier {
    pub fn at(self, t: f32) -> f32 {
        if !(t > 0.0) {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let t = f64::from(t);
        let curve = |a: f64, b: f64, u: f64| 3.0 * a * u * (1.0 - u).powi(2) + 3.0 * b * u * u * (1.0 - u) + u.powi(3);
        let (x1, x2) = (f64::from(self.x1), f64::from(self.x2));
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if curve(x1, x2, mid) < t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        curve(f64::from(self.y1), f64::from(self.y2), (lo + hi) / 2.0) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    None,
    CubicBezier(CubicBezier),
    Spring,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub duration_ms: u32,
    pub easing: Easing,
}

impl Motion {
    pub fn seconds(self) -> f32 {
        self.duration_ms as f32 / 1000.0
    }

    pub fn progress(self, elapsed_seconds: f32) -> f32 {
        if self.duration_ms == 0 {
            return 1.0;
        }
        let t = (f64::from(elapsed_seconds) / f64::from(self.seconds())).max(0.0);
        match self.easing {
            Easing::None => 1.0,
            Easing::CubicBezier(curve) => curve.at(t.min(1.0) as f32),
            Easing::Spring => {
                let x = f64::from(omega_settle()) * t;
                (1.0 - (1.0 + x) * (-x).exp()) as f32
            }
        }
    }

    pub fn spring(self) -> Option<Spring> {
        match self.easing {
            Easing::Spring if self.duration_ms > 0 => Some(Spring::settling_in(self.seconds())),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Follower {
    pub position: f32,
    pub velocity: f32,
}

impl Spring {
    pub fn settling_in(seconds: f32) -> Self {
        Self { omega: if seconds > 0.0 { omega_settle() / seconds } else { f32::INFINITY } }
    }

    pub fn step(self, follower: Follower, target: f32, dt: f32) -> Follower {
        let settled = Follower { position: target, velocity: 0.0 };
        if !self.omega.is_finite() {
            return settled;
        }
        if dt == 0.0 {
            return follower;
        }
        let (w, dt, target) = (f64::from(self.omega), f64::from(dt), f64::from(target));
        let e = (-w * dt).exp();
        if e == 0.0 {
            return settled;
        }
        let x = f64::from(follower.position) - target;
        let tmp = (f64::from(follower.velocity) + w * x) * dt;
        let next = Follower { position: (target + (x + tmp) * e) as f32, velocity: ((f64::from(follower.velocity) - w * tmp) * e) as f32 };
        if next.position == follower.position && next.velocity.abs() <= follower.velocity.abs() { settled } else { next }
    }
}

pub fn scroll_tau() -> f32 {
    crate::live::get().map_or(crate::generated::MOTIONS.scroll, |live| live.motions.scroll).seconds()
}

pub fn scroll_eps(scale: f32) -> f32 {
    0.25 / scale.max(1.0)
}

pub fn scroll_drift_eps() -> f32 {
    0.5
}

pub fn first_step(dt: f64) -> f64 {
    if dt > 0.05 { 1.0 / 120.0 } else { dt }
}

pub fn glide_step(current: f32, target: f32, dt: f32, tau: f32, eps: f32, launching: bool) -> f32 {
    let diff = target - current;
    if diff == 0.0 || diff.abs() <= eps {
        return target;
    }
    let step_dt = if launching { first_step(f64::from(dt)).max(0.0) as f32 } else { dt.clamp(0.0, 0.05) };
    if step_dt <= 0.0 {
        return current;
    }
    let alpha = 1.0 - (-step_dt / tau.max(0.001)).exp();
    let next = current + diff * alpha;
    if (target - next).abs() <= eps || next == current { target } else { next }
}

pub fn list_glide_step(current: f32, target: f32, dt: f32, motion: Motion) -> (f32, f32) {
    let step_dt = dt.clamp(0.0, 0.05);
    if step_dt <= 0.0 {
        return (current, 0.0);
    }
    let max_tau = scroll_tau().max(0.001);
    let min_tau = 0.035_f32.min(max_tau);
    let tau = (motion.duration_ms as f32 * 0.00035).clamp(min_tau, max_tau);
    let alpha = 1.0 - (-step_dt / tau).exp();
    let next = current + (target - current) * alpha;
    let settled = (target - next).abs() <= 0.25 || next == current;
    (if settled { target } else { next }, step_dt)
}
