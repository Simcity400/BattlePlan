use std::collections::{HashMap, HashSet};

use scene_marks::motion::{AxisFollower, AxisRules, DomainFollower};
use scene_marks::{Key, Point, Scene, Transform, Wave};
use scene_style::{Easing, Follower, Motion, Spring, Tokens};

use crate::out::{AxisKey, Picture, Ranked};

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub up: bool,
    pub age: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Travel {
    pub places: u32,
    pub rising: bool,
}

impl Travel {
    pub fn between(from: u32, to: u32) -> Self {
        Self { places: from.abs_diff(to), rising: to < from }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lift {
    Entering,
    Still,
    Moving(Travel),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub place: u32,
    pub lift: Lift,
}

#[derive(Clone, Debug)]
struct Placing {
    place: u32,
    cue: Option<Cue>,
    lift: Lift,
    leave: Option<f32>,
    offset: f32,
    reach: f32,
    follower: Follower,
    slots: Vec<(Key, Transform)>,
}

#[derive(Clone, Debug)]
struct Leaving {
    row: Key,
    to: f32,
    offset: f32,
    reach: f32,
    follower: Follower,
    slots: Vec<(Key, Transform)>,
}

struct Shown {
    ranked: Ranked,
    at: Transform,
    span: (f32, f32),
    lit: f32,
    up: bool,
    lift: Lift,
}

#[derive(Clone, Debug, Default)]
pub struct Pose {
    glides: HashMap<Key, Follower>,
    labels: HashMap<Key, Follower>,
    stacked: HashSet<Key>,
    axes: HashMap<AxisKey, AxisFollower>,
    domains: HashMap<AxisKey, DomainFollower>,
    shown: HashMap<AxisKey, f32>,
    seen: HashSet<Key>,
    ranks: HashMap<Key, Placing>,
    leaving: Vec<Leaving>,
    hour: Option<i32>,
    quick: f32,
    timing: Option<scene_style::RankCue>,
}

pub fn cue_opacity(age: f32, show: f32, fade: f32) -> f32 {
    if fade <= 0.0 {
        return if age < show { 1.0 } else { 0.0 };
    }
    (age / fade).min((show + fade - age) / fade).clamp(0.0, 1.0)
}

pub fn jumped(from: Option<i32>, to: Option<i32>, hours: u32) -> bool {
    matches!((from, to), (Some(a), Some(b)) if a.abs_diff(b) > hours)
}

fn overlaps(a: (f32, f32), b: (f32, f32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn crossing(spans: &[(f32, f32)]) -> Vec<bool> {
    let mut by_top: Vec<usize> = (0..spans.len()).collect();
    by_top.sort_by(|&a, &b| spans[a].0.total_cmp(&spans[b].0));
    let mut crossed = vec![false; spans.len()];
    let mut reach = f32::NEG_INFINITY;
    for (k, &i) in by_top.iter().enumerate() {
        let (top, bottom) = spans[i];
        crossed[i] = top < reach || by_top.get(k + 1).is_some_and(|&j| spans[j].0 < bottom);
        reach = reach.max(bottom);
    }
    crossed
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

    pub fn cue(&self, row: Key) -> Option<Cue> {
        self.ranks.get(&row).and_then(|p| p.cue)
    }

    pub fn standings(&self) -> impl Iterator<Item = (Key, Standing)> + '_ {
        self.ranks.iter().map(|(row, p)| (*row, Standing { place: p.place, lift: p.lift }))
    }

    pub fn due(&self) -> Option<f32> {
        let cue = self.timing?;
        let (show, fade) = (seconds(cue.show_ms), seconds(cue.fade_ms));
        let cues = self.ranks.values().filter_map(|p| p.cue).map(|c| if c.age >= fade && c.age < show { show - c.age } else { 0.0 });
        let leaving = (!self.leaving.is_empty()).then_some(0.0);
        let quick = (self.quick > 0.0).then_some(0.0);
        cues.chain(leaving).chain(quick).reduce(f32::min)
    }

    pub fn apply<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, scene: &mut Scene) -> bool {
        let snap = clock.reduced || clock.reset;
        let mut moved = false;
        scene.set_fraction(clock.fraction);

        let cue = tokens.followers.rank_cue;
        self.timing = Some(cue);
        let quick_for = seconds(cue.jump_ms);
        let jump = !snap && jumped(self.hour, picture.hour, cue.jump_hour_count);
        self.hour = picture.hour.or(self.hour);
        self.quick = if snap {
            0.0
        } else if jump {
            quick_for
        } else {
            (self.quick - clock.dt).max(0.0)
        };
        let quick = self.quick > 0.0;

        let rank = tokens.followers.rank_follower;
        let settle = (f64::from(rank.interval_count) * f64::from(clock.interval)).clamp(f64::from(seconds(rank.min_ms)), f64::from(seconds(rank.max_ms))) as f32;
        let spring = Spring::settling_in(if quick { quick_for } else { settle });
        let axis_tokens = tokens.followers.axis_follower;
        let rules = AxisRules {
            settle: if quick { quick_for } else { tokens.motion.axis.seconds() },
            grow: axis_tokens.grow_ratio,
            shrink_ratio: axis_tokens.shrink_ratio,
            shrink_delay: if quick { 0.0 } else { seconds(axis_tokens.shrink_delay_ms) },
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
        let mut glided = std::mem::take(&mut self.stacked);
        glided.clear();
        for s in &picture.stacks {
            let Some(&domain) = domains.get(&s.axis) else { continue };
            let wanted = s.wanted(clock.fraction, domain);
            let placed = s.placed(&wanted);
            let mut at = placed.clone();
            if s.glide {
                let sprung: Vec<(Follower, Follower)> = s
                    .items
                    .iter()
                    .zip(&placed)
                    .map(|(item, &y)| {
                        let fresh = Follower { position: y, velocity: 0.0 };
                        let before = self.labels.get(&item.key).copied().unwrap_or(fresh);
                        (before, if snap || quick { fresh } else { spring.step(before, y, clock.dt) })
                    })
                    .collect();
                for (y, (_, f)) in at.iter_mut().zip(&sprung) {
                    *y = f.position;
                }
                s.kept_apart(&mut at, &placed);
                for ((item, &y), (before, f)) in s.items.iter().zip(&at).zip(sprung) {
                    let f = Follower { position: y, ..f };
                    moved |= before != f;
                    self.labels.insert(item.key, f);
                    glided.insert(item.key);
                }
            }
            for ((item, y), w) in s.items.iter().zip(at).zip(wanted) {
                scene.set_transform(item.key, Transform { translate: Point::new(item.x, y), scale: Point::new(1.0, 1.0), opacity: s.opacity });
                if let Some(leader) = item.leader {
                    scene.set_transform(leader.key, leader.transform(w, y, s.opacity));
                }
            }
        }
        self.labels.retain(|k, _| glided.contains(k));
        self.stacked = glided;

        let shown_before = !self.ranks.is_empty();
        let mut entering: HashMap<Key, f32> = HashMap::new();
        if shown_before && !snap {
            for r in picture.ranked.iter().filter(|r| !self.ranks.contains_key(&r.row)) {
                let Some(enter) = r.enter else { continue };
                for key in r.keys() {
                    entering.insert(key, enter);
                }
            }
        }
        let rows: HashSet<Key> = picture.ranked.iter().flat_map(Ranked::keys).collect();
        let mut posed: HashMap<Key, (Transform, f32, f32)> = HashMap::with_capacity(rows.len());

        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        for m in &picture.moving {
            let y = if m.glide {
                let fresh = Follower { position: entering.get(&m.key).copied().unwrap_or(m.y), velocity: 0.0 };
                let before = self.glides.get(&m.key).copied().unwrap_or(fresh);
                let f = self.glides.entry(m.key).or_insert(fresh);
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
            let transform = Transform { translate: Point::new(m.x, (m.offset + y).round()), scale: Point::new(sx, 1.0), opacity: m.opacity };
            scene.set_transform(m.key, transform);
            if rows.contains(&m.key) {
                posed.insert(m.key, (transform, m.y, m.offset));
            }
        }
        self.glides.retain(|k, _| seen.contains(k));
        self.shown = shown;
        self.seen = seen;

        moved |= self.rank(picture, clock, tokens, scene, &posed, snap || jump, spring);

        for p in &picture.pulses {
            let live = !clock.reduced && (clock.playing || !p.only_playing) && p.period > 0.0;
            scene.set_transform(p.key, Transform::IDENTITY.with_opacity(p.high));
            scene.set_wave(p.key, live.then(|| Wave::between(p.low, p.high, p.period).phased(p.phase)));
        }
        moved
    }

    #[expect(clippy::too_many_arguments, reason = "a ranking's step reads the picture, the clock and the rows just posed, and writes the scene")]
    fn rank<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, scene: &mut Scene, posed: &HashMap<Key, (Transform, f32, f32)>, quiet: bool, spring: Spring) -> bool {
        let snap = clock.reduced || clock.reset;
        let cue = tokens.followers.rank_cue;
        let (show, fade) = (seconds(cue.show_ms), seconds(cue.fade_ms));
        let shown_before = !self.ranks.is_empty();
        let mut moved = false;
        let mut next = HashMap::with_capacity(picture.ranked.len());
        let mut shown = Vec::with_capacity(picture.ranked.len());
        for r in &picture.ranked {
            let before = self.ranks.remove(&r.row);
            let cued = if quiet {
                None
            } else {
                match &before {
                    Some(p) if p.place != r.place => Some(Cue { up: r.place < p.place, age: 0.0 }),
                    Some(p) => p.cue.map(|c| Cue { age: c.age + clock.dt, ..c }).filter(|c| c.age < show + fade),
                    None => None,
                }
            };
            let Some(&(at, target, offset)) = posed.get(&r.row) else { continue };
            let landed = (at.translate.y - (offset + target).round()).abs() < 1.0;
            let lift = match &before {
                _ if snap || landed => Lift::Still,
                Some(p) if p.place != r.place => Lift::Moving(Travel::between(p.place, r.place)),
                Some(p) => p.lift,
                None if shown_before && r.enter.is_some() => Lift::Entering,
                None => Lift::Still,
            };
            moved |= cued.is_some() || lift != Lift::Still;
            let lit = cued.map_or(0.0, |c| cue_opacity(c.age, show, fade));
            let span = (at.translate.y, at.translate.y + r.reach);
            shown.push(Shown { ranked: *r, at, span, lit, up: cued.is_some_and(|c| c.up), lift });
            let follower = self.glides.get(&r.row).copied().unwrap_or(Follower { position: target, velocity: 0.0 });
            next.insert(r.row, Placing { place: r.place, cue: cued, lift, leave: r.leave, offset, reach: r.reach, follower, slots: Vec::new() });
        }
        if snap {
            self.leaving.clear();
        } else {
            self.leaving.extend(self.ranks.drain().map(|(row, p)| Leaving { row, to: p.leave.unwrap_or(p.follower.position), offset: p.offset, reach: p.reach, follower: p.follower, slots: p.slots }));
        }
        self.leaving.retain_mut(|l| {
            if next.contains_key(&l.row) {
                return false;
            }
            l.follower = spring.step(l.follower, l.to, clock.dt);
            let y = (l.offset + l.follower.position).round();
            let under = shown.iter().any(|s| overlaps(s.span, (y, y + l.reach)));
            let mut alive = false;
            for (key, t) in &l.slots {
                let opacity = if under { 0.0 } else { t.opacity };
                alive |= scene.set_transform(*key, Transform { translate: Point::new(t.translate.x, y), opacity, ..*t });
            }
            moved |= alive;
            alive
        });
        let spans: Vec<(f32, f32)> = shown.iter().map(|s| s.span).collect();
        let crossed = crossing(&spans);
        for (i, s) in shown.iter().enumerate() {
            let r = &s.ranked;
            let hidden = s.lift == Lift::Entering && shown[i + 1..].iter().any(|above| above.lift == Lift::Entering && overlaps(s.span, above.span));
            let lifted = s.lift != Lift::Still || crossed[i];
            let at = |opacity: f32| Transform { translate: s.at.translate, scale: Point::new(1.0, 1.0), opacity: if hidden { 0.0 } else { s.at.opacity * opacity } };
            let marks = [(r.lift, at(if lifted { 1.0 } else { 0.0 })), (r.up, at(if s.up { s.lit } else { 0.0 })), (r.down, at(if s.up { 0.0 } else { s.lit }))];
            for (key, t) in marks {
                scene.set_transform(key, t);
            }
            let mut slots: Vec<(Key, Transform)> = r.keys().filter_map(|key| posed.get(&key).map(|(t, ..)| (key, *t))).collect();
            if hidden {
                for &(key, t) in &slots {
                    scene.set_transform(key, Transform { opacity: 0.0, ..t });
                }
            }
            slots.extend(marks);
            if let Some(p) = next.get_mut(&r.row) {
                p.slots = slots;
            }
        }
        self.ranks = next;
        moved
    }
}

pub fn seconds(ms: u32) -> f32 {
    Motion { duration_ms: ms, easing: Easing::None }.seconds()
}
