use scene_style::{Follower, Spring};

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
        } else if target <= shown * (1.0 - rules.shrink_ratio) {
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
