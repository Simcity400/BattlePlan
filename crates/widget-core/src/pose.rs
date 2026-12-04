use std::collections::{HashMap, HashSet};

use scene_marks::motion::{AxisFollower, AxisRules, DomainFollower};
use scene_marks::{Key, Point, Scene, Transform, Wave};
use scene_style::{Easing, Follower, Motion, Spring, Tokens};

use crate::out::{AxisKey, Picture};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub dt: f32,
    pub fraction: f32,
    pub interval: f32,
    pub playing: bool,
    pub reduced: bool,
    pub reset: bool,
}

impl Clock {
    pub fn still(fraction: f32) -> Self {
        Self { dt: 0.0, fraction, interval: f32::INFINITY, playing: false, reduced: false, reset: true }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Pose {
    glides: HashMap<Key, Follower>,
    axes: HashMap<AxisKey, AxisFollower>,
    domains: HashMap<AxisKey, DomainFollower>,
    shown: HashMap<AxisKey, f32>,
    seen: HashSet<Key>,
}

impl Pose {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shown(&self, axis: AxisKey) -> Option<f32> {
        self.axes.get(&axis).map(AxisFollower::value)
    }

    pub fn domain(&self, axis: AxisKey) -> Option<(f32, f32)> {
        self.domains.get(&axis).map(DomainFollower::value)
    }

    pub fn apply<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, scene: &mut Scene) -> bool {
        let snap = clock.reduced || clock.reset;
        let mut moved = false;
        scene.set_fraction(clock.fraction);

        let rank = tokens.followers.rank_follower;
        let settle = (f64::from(rank.interval_count) * f64::from(clock.interval)).clamp(f64::from(seconds(rank.min_ms)), f64::from(seconds(rank.max_ms))) as f32;
        let spring = Spring::settling_in(settle);
        let axis_tokens = tokens.followers.axis_follower;
        let rules = AxisRules {
            settle: tokens.motion.axis.seconds(),
            grow: axis_tokens.grow_ratio,
            shrink_ratio: axis_tokens.shrink_ratio,
            shrink_delay: seconds(axis_tokens.shrink_delay_ms),
        };

        let mut shown = std::mem::take(&mut self.shown);
        shown.clear();
        for axis in &picture.axes {
            let data = axis.data.at(clock.fraction);
            let target = axis.target.max(data);
            let before = self.axes.get(&axis.key).copied().unwrap_or_else(|| AxisFollower::at(target));
            let follower = self.axes.entry(axis.key).or_insert_with(|| AxisFollower::at(target));
            if snap {
                *follower = AxisFollower::at(target);
            } else {
                follower.step(target, data, &rules, clock.dt);
            }
            moved |= before != *follower;
            shown.insert(axis.key, follower.value());
        }
        self.axes.retain(|k, _| shown.contains_key(k));

        let mut domains: HashMap<AxisKey, (f32, f32)> = HashMap::with_capacity(picture.domains.len());
        for d in &picture.domains {
            let data = d.data_at(clock.fraction);
            let target = (d.target.0.min(data.0), d.target.1.max(data.1));
            let before = self.domains.get(&d.key).copied().unwrap_or_else(|| DomainFollower::at(target.0, target.1));
            let follower = self.domains.entry(d.key).or_insert_with(|| DomainFollower::at(target.0, target.1));
            if snap {
                *follower = DomainFollower::at(target.0, target.1);
            } else {
                follower.step(target, data, &rules, clock.dt);
            }
            moved |= before != *follower;
            domains.insert(d.key, follower.value());
        }
        self.domains.retain(|k, _| domains.contains_key(k));
        for p in &picture.projections {
            let domain = p.y.and_then(|(k, _)| domains.get(&k).copied());
            scene.set_transform(p.key, p.transform(clock.fraction, domain));
        }
        for s in &picture.stacks {
            let Some(&domain) = domains.get(&s.axis) else { continue };
            for (item, y) in s.items.iter().zip(s.place(clock.fraction, domain)) {
                scene.set_transform(item.key, Transform { translate: Point::new(item.x, y), scale: Point::new(1.0, 1.0), opacity: s.opacity });
            }
        }

        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        for m in &picture.moving {
            let y = if m.glide {
                let before = self.glides.get(&m.key).copied().unwrap_or(Follower { position: m.y, velocity: 0.0 });
                let f = self.glides.entry(m.key).or_insert(Follower { position: m.y, velocity: 0.0 });
                *f = if snap { Follower { position: m.y, velocity: 0.0 } } else { spring.step(*f, m.y, clock.dt) };
                moved |= before != *f;
                seen.insert(m.key);
                f.position
            } else {
                m.y
            };
            let sx = match m.axis {
                Some((key, sign)) => {
                    let axis = picture.axes.iter().find(|a| a.key == key);
                    match (axis, shown.get(&key)) {
                        (Some(a), Some(&s)) => sign * a.scale_at(s),
                        _ => 0.0,
                    }
                }
                None => 1.0,
            };
            scene.set_transform(
                m.key,
                Transform { translate: Point::new(m.x, (m.offset + y).round()), scale: Point::new(sx, 1.0), opacity: m.opacity },
            );
        }
        self.glides.retain(|k, _| seen.contains(k));
        self.shown = shown;
        self.seen = seen;

        for p in &picture.pulses {
            let live = !clock.reduced && (clock.playing || !p.only_playing) && p.period > 0.0;
            scene.set_transform(p.key, Transform::IDENTITY.with_opacity(p.high));
            scene.set_wave(p.key, live.then(|| Wave::between(p.low, p.high, p.period).phased(p.phase)));
        }
        moved
    }
}

pub fn seconds(ms: u32) -> f32 {
    Motion { duration_ms: ms, easing: Easing::None }.seconds()
}
