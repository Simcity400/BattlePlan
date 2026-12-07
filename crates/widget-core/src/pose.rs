use std::collections::{HashMap, HashSet};

use scene_marks::motion::{AxisFollower, AxisRules, DomainFollower};
use scene_marks::{Key, Nudge, Point, Scene, Transform, Wave};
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

#[derive(Clone, Debug)]
struct Placing {
    place: u32,
    rising: bool,
    cue: Option<Cue>,
    leave: Option<f32>,
    offset: f32,
    follower: Follower,
    slots: Vec<(Key, Transform)>,
}

#[derive(Clone, Debug)]
struct Leaving {
    row: Key,
    from: f32,
    to: f32,
    offset: f32,
    follower: Follower,
    slots: Vec<(Key, Transform)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Phased {
    from: scene_marks::Lanes,
    phases: crate::out::Phases,
    age: f32,
}

impl Phased {
    fn at(&self, to: scene_marks::Lanes) -> (scene_marks::Lanes, f32, bool) {
        let (first, second) = (self.phases.first.seconds(), self.phases.second.seconds());
        let lerp = |a: scene_marks::Lanes, b: scene_marks::Lanes, k: f32| -> scene_marks::Lanes { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k) };
        let tint_first = self.phases.tint_first;
        if self.age < first {
            let k = self.phases.first.progress(self.age);
            return (lerp(self.from, self.phases.via, k), if tint_first { 1.0 - k } else { 1.0 }, false);
        }
        let k = self.phases.second.progress(self.age - first);
        (lerp(self.phases.via, to, k), if tint_first { 0.0 } else { 1.0 - k }, self.age >= first + second)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Ease {
    to: [Follower; scene_marks::NUDGE_LANES],
    shade: Follower,
    phased: Option<Phased>,
}

impl Ease {
    fn at(to: scene_marks::Lanes, shade: f32) -> Self {
        let rest = |position: f32| Follower { position, velocity: 0.0 };
        Self { to: to.map(rest), shade: rest(shade), phased: None }
    }

    fn nudge(&self, to: scene_marks::Lanes, shade: f32) -> Nudge {
        let tint = self.phased.map_or(scene_marks::UNTINTED, |p| {
            let (_, k, _) = p.at(to);
            p.phases.tint.map(|t| t * k)
        });
        Nudge { by: std::array::from_fn(|i| self.to[i].position - to[i]), shade: self.shade.position - shade, tint }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Slid {
    x: Follower,
    y: Follower,
    sx: Follower,
    sy: Follower,
}

impl Slid {
    fn at(at: Point, scale: Point) -> Self {
        let still = |position| Follower { position, velocity: 0.0 };
        Self { x: still(at.x), y: still(at.y), sx: still(scale.x), sy: still(scale.y) }
    }

    fn step(&self, to: &Slid, spring: Spring, dt: f32) -> Self {
        Self { x: spring.step(self.x, to.x.position, dt), y: spring.step(self.y, to.y.position, dt), sx: spring.step(self.sx, to.sx.position, dt), sy: spring.step(self.sy, to.sy.position, dt) }
    }
}

#[derive(Clone, Copy, Debug)]
struct Gone {
    slide: crate::out::Slide,
    slid: Slid,
    along: (Option<(Key, f32)>, Option<(Key, f32)>),
}

#[derive(Clone, Debug, Default)]
pub struct Pose {
    glides: HashMap<Key, Follower>,
    slides: HashMap<Key, (Slid, crate::out::Slide)>,
    gone: Vec<Gone>,
    lengths: HashMap<Key, Follower>,
    eases: HashMap<Key, Ease>,
    labels: HashMap<Key, Follower>,
    stacked: HashSet<Key>,
    axes: HashMap<AxisKey, AxisFollower>,
    domains: HashMap<AxisKey, DomainFollower>,
    shown: HashMap<AxisKey, f32>,
    seen: HashSet<Key>,
    ranks: HashMap<Key, Placing>,
    leaving: Vec<Leaving>,
    order: HashMap<Key, f32>,
    order_age: f32,
    reordered: bool,
    hour: Option<i32>,
    quick: f32,
    glide: (f32, f32),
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

fn in_front(rows: &[(f32, f32, f32)], overlap: f32) -> Vec<bool> {
    let mut by_top: Vec<usize> = (0..rows.len()).collect();
    by_top.sort_by(|&a, &b| rows[a].0.total_cmp(&rows[b].0));
    let mut front = vec![false; rows.len()];
    for (k, &i) in by_top.iter().enumerate() {
        let (_, bottom, place) = rows[i];
        for &j in by_top[k + 1..].iter().take_while(|&&j| rows[j].0 < bottom - overlap) {
            let ahead = if place < rows[j].2 { i } else { j };
            front[ahead] = true;
        }
    }
    front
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

    pub fn length(&self, key: Key) -> Option<f32> {
        self.lengths.get(&key).map(|f| f.position)
    }

    pub fn held(&self) -> impl Iterator<Item = (Key, f32)> + '_ {
        self.order.iter().map(|(&key, &y)| (key, y))
    }

    pub fn take_reordered(&mut self) -> bool {
        std::mem::take(&mut self.reordered)
    }

    pub fn due(&self) -> Option<f32> {
        let cue = self.timing?;
        let (show, fade) = (seconds(cue.show_ms), seconds(cue.fade_ms));
        let cues = self.ranks.values().filter_map(|p| p.cue).map(|c| if c.age >= fade && c.age < show { show - c.age } else { 0.0 });
        let leaving = (!self.leaving.is_empty() || !self.gone.is_empty()).then_some(0.0);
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
        self.glide.1 = (self.glide.1 - clock.dt).max(0.0);
        if let Some(asked) = picture.glide
            && (self.glide.1 <= 0.0 || asked >= self.glide.0)
        {
            self.glide = (asked, asked);
        }
        let glide = if quick || self.glide.1 <= 0.0 { spring } else { Spring::settling_in(self.glide.0) };
        let axis_tokens = tokens.followers.axis_follower;
        let rules = AxisRules {
            settle: if quick { quick_for } else { tokens.motion.axis.seconds() },
            grow: axis_tokens.grow_ratio,
            shrink_ratio: axis_tokens.shrink_ratio,
            shrink_delay: if quick { 0.0 } else { seconds(axis_tokens.shrink_delay_ms) },
        };

        let (lengths, (reached, aimed), length_moved) = self.ease_lengths(picture, clock, tokens, snap || quick);
        moved |= length_moved;

        let mut shown = std::mem::take(&mut self.shown);
        shown.clear();
        for axis in &picture.axes {
            let data = axis.data.at(clock.fraction);
            let floor = reached.get(&axis.key).copied().unwrap_or(data);
            let target = axis.target.max(data);
            let rest = AxisFollower::at(target.max(floor));
            let fitted = axis.target <= data && aimed.get(&axis.key).is_some_and(|&a| a > 0.0 && (a - data).abs() <= data * scene_marks::AXIS_FIT_TOLERANCE);
            let before = self.axes.get(&axis.key).copied().unwrap_or(rest);
            let follower = self.axes.entry(axis.key).or_insert(rest);
            if snap {
                *follower = rest;
            } else if fitted {
                *follower = AxisFollower::at(floor);
            } else {
                follower.step(target, floor, &rules, clock.dt);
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
                let rested = at.iter().zip(&placed).all(|(y, rest)| (y - rest).abs().round() == 0.0);
                if rested {
                    at.clone_from(&placed);
                }
                for ((item, &y), (before, f)) in s.items.iter().zip(&at).zip(sprung) {
                    let f = Follower { position: y, velocity: if rested { 0.0 } else { f.velocity } };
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
        let repaint = self.hold_order(picture, &rows, clock, settle, snap || quick) && !snap && !quick;
        moved |= repaint;
        let mut posed: HashMap<Key, (Transform, f32, f32)> = HashMap::with_capacity(rows.len());

        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        for m in &picture.moving {
            let target = self.order.get(&m.key).copied().unwrap_or(m.y);
            let y = if m.glide {
                let fresh = Follower { position: entering.get(&m.key).copied().unwrap_or(target), velocity: 0.0 };
                let before = self.glides.get(&m.key).copied().unwrap_or(fresh);
                let f = self.glides.entry(m.key).or_insert(fresh);
                *f = if snap {
                    Follower { position: target, velocity: 0.0 }
                } else if repaint && rows.contains(&m.key) {
                    *f
                } else {
                    glide.step(*f, target, clock.dt)
                };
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
                        (Some(a), Some(&s)) => sign * a.scale_at(s) * lengths.get(&m.key).copied().unwrap_or(1.0),
                        _ => 0.0,
                    }
                }
                None => 1.0,
            };
            let transform = Transform { translate: Point::new(m.x, (m.offset + y).round()), scale: Point::new(sx, 1.0), opacity: m.opacity };
            scene.set_transform(m.key, transform);
            if rows.contains(&m.key) {
                posed.insert(m.key, (transform, target, m.offset));
            }
        }
        self.glides.retain(|k, _| seen.contains(k));
        moved |= self.slide(picture, scene, snap, glide, clock.dt);
        for t in &picture.ticks {
            let (Some(a), Some(&s)) = (picture.axes.iter().find(|a| a.key == t.axis), shown.get(&t.axis)) else { continue };
            for (label, left) in t.labels.iter().zip(t.placed(a.scale_at(s), s)) {
                let transform = Transform { translate: Point::new(left.unwrap_or(0.0), 0.0), scale: Point::new(1.0, 1.0), opacity: if left.is_some() { t.opacity } else { 0.0 } };
                scene.set_transform(label.key, transform);
            }
        }
        self.shown = shown;
        self.seen = seen;

        moved |= self.ease_marks(picture, clock, tokens, scene, snap || quick);
        let mut riders: HashMap<Key, Vec<Key>> = HashMap::new();
        for e in &picture.eased {
            riders.entry(e.within).or_default().push(e.key);
        }
        moved |= self.rank(picture, clock, tokens, scene, (&posed, &riders), snap || jump, spring);

        for p in &picture.pulses {
            let live = !clock.reduced && (clock.playing || !p.only_playing) && p.period > 0.0;
            scene.set_transform(p.key, Transform::IDENTITY.with_opacity(p.high));
            scene.set_wave(p.key, live.then(|| Wave::between(p.low, p.high, p.period).phased(p.phase)));
        }
        moved
    }

    fn slide<T>(&mut self, picture: &Picture<T>, scene: &mut Scene, snap: bool, spring: Spring, dt: f32) -> bool {
        let mut moved = false;
        let at: HashMap<Key, Point> = picture.slides.iter().map(|s| (s.key, s.at)).collect();
        let (back, mut gone): (Vec<Gone>, Vec<Gone>) = std::mem::take(&mut self.gone).into_iter().partition(|g| at.contains_key(&g.slide.key));
        let back: HashMap<Key, Slid> = back.into_iter().map(|g| (g.slide.key, g.slid)).collect();
        let mut next = HashMap::with_capacity(picture.slides.len());
        for s in &picture.slides {
            let target = Slid::at(s.at, crate::out::UNSCALED);
            let fresh = s.enter.map_or(target, |(at, scale)| Slid::at(at, scale));
            let before = self.slides.get(&s.key).map(|&(slid, _)| slid).or_else(|| back.get(&s.key).copied()).unwrap_or(fresh);
            let now = if snap { target } else { before.step(&target, spring, dt) };
            moved |= before != now;
            next.insert(s.key, (now, *s));
            slid_to(scene, s, &now);
            if let Some(plate) = s.lift {
                let away = (now.x.position - target.x.position).abs() >= 1.0 || (now.y.position - target.y.position).abs() >= 1.0;
                let at = Point::new((s.offset.x + now.x.position).round(), (s.offset.y + now.y.position).round());
                scene.set_transform(plate, Transform { translate: at, scale: Point::new(1.0, 1.0), opacity: if away { s.opacity } else { 0.0 } });
            }
        }
        let left = std::mem::replace(&mut self.slides, next);
        let members = &picture.members;
        let absent = |e: &Option<crate::out::Exit>| e.is_some_and(|e| !members.contains(&e.member));
        let departed = left.iter().filter(|(key, (_, s))| !at.contains_key(key) && !members.is_empty() && s.leave.is_some_and(|l| absent(&l.x) || absent(&l.y)));
        if snap {
            scene.end_exits(gone.iter().map(|g| g.slide.key).chain(departed.map(|(key, _)| *key)).collect::<Vec<_>>());
            return moved;
        }
        let anchor = |e: &Option<crate::out::Exit>, axis: fn(Point) -> f32| e.and_then(|e| e.along).filter(|o| at.contains_key(o)).and_then(|o| left.get(&o).map(|(_, s)| (o, axis(s.at))));
        gone.extend(departed.filter_map(|(_, &(slid, slide))| slide.leave.map(|l| Gone { slide, slid, along: (anchor(&l.x, |p| p.x), anchor(&l.y, |p| p.y)) })));
        let mut ended = Vec::new();
        gone.retain_mut(|g| {
            let Some(leave) = g.slide.leave else { return false };
            let aim = |e: Option<crate::out::Exit>, along: Option<(Key, f32)>, own: f32, axis: fn(Point) -> f32| match e {
                Some(e) if !members.contains(&e.member) => e.to,
                _ => along.and_then(|(o, then)| at.get(&o).map(|&now| own + axis(now) - then)).unwrap_or(own),
            };
            let to = Point::new(aim(leave.x, g.along.0, g.slide.at.x, |p| p.x), aim(leave.y, g.along.1, g.slide.at.y, |p| p.y));
            if !scene.hold_exit(g.slide.key) {
                return false;
            }
            let scale = leave.fit.map_or(crate::out::UNSCALED, |f| f.scale);
            let now = g.slid.step(&Slid::at(to, scale), spring, dt);
            moved |= now != g.slid;
            g.slid = now;
            slid_to(scene, &g.slide, &now);
            let fitted = leave.fit.is_none_or(|f| f.rests(now.sx.position, now.sy.position));
            let arrived = (now.x.position - to.x).abs() < 1.0 && (now.y.position - to.y).abs() < 1.0 && fitted;
            if arrived {
                ended.push(g.slide.key);
            }
            !arrived
        });
        scene.end_exits(ended);
        self.gone = gone;
        moved
    }

    fn hold_order<T>(&mut self, picture: &Picture<T>, rows: &HashSet<Key>, clock: &Clock, settle: f32, fresh: bool) -> bool {
        let wanted: HashMap<Key, f32> = picture.moving.iter().filter(|m| rows.contains(&m.key)).map(|m| (m.key, m.y)).collect();
        self.order_age = if fresh { f32::INFINITY } else { self.order_age + clock.dt };
        if wanted == self.order {
            return false;
        }
        let same_rows = self.order.len() == wanted.len() && wanted.keys().all(|key| self.order.contains_key(key));
        let placed = self.order.iter().all(|(key, &y)| self.glides.get(key).is_none_or(|f| (f.position - y).abs() < 1.0));
        if fresh || !same_rows || (placed && self.order_age >= settle) {
            self.reordered |= picture.painted.iter().any(|rows| crate::out::paint_order(rows, &picture.layers) != crate::out::paint_order(rows, &wanted));
            self.order = wanted;
            self.order_age = if fresh { f32::INFINITY } else { 0.0 };
            return true;
        }
        false
    }

    fn ease_lengths<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, snap: bool) -> (HashMap<Key, f32>, (HashMap<AxisKey, f32>, HashMap<AxisKey, f32>), bool) {
        let spring = Spring::settling_in(seconds(tokens.followers.bar_follower.settle_ms));
        let axis_of: HashMap<Key, AxisKey> = picture.moving.iter().filter_map(|m| m.axis.map(|(axis, _)| (m.key, axis))).collect();
        let mut ratios = HashMap::with_capacity(picture.lengths.len());
        let mut reached: HashMap<AxisKey, f32> = HashMap::new();
        let mut aimed: HashMap<AxisKey, f32> = HashMap::new();
        let mut kept = HashMap::with_capacity(picture.lengths.len());
        let mut moved = false;
        for l in &picture.lengths {
            let target = l.length.at(clock.fraction).max(0.0);
            let before = self.lengths.get(&l.key).copied();
            let f = match before {
                Some(f) if !snap && target > f32::EPSILON => {
                    let f = spring.step(f, target, clock.dt);
                    Follower { position: f.position.max(0.0), velocity: f.velocity }
                }
                _ => Follower { position: target, velocity: 0.0 },
            };
            moved |= before != Some(f);
            kept.insert(l.key, f);
            if target > f32::EPSILON {
                ratios.insert(l.key, f.position / target);
            }
            if let Some(&axis) = axis_of.get(&l.key) {
                let at = reached.entry(axis).or_insert(0.0);
                *at = at.max(f.position);
                let aim = aimed.entry(axis).or_insert(0.0);
                *aim = aim.max(target);
            }
        }
        self.lengths = kept;
        (ratios, (reached, aimed), moved)
    }

    fn ease_marks<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, scene: &mut Scene, snap: bool) -> bool {
        let spring = Spring::settling_in(seconds(tokens.followers.bar_follower.settle_ms));
        let mut kept = HashMap::with_capacity(picture.eased.len());
        let mut moved = false;
        let shown = !self.eases.is_empty();
        for e in &picture.eased {
            let (to, shade) = e.at(clock.fraction);
            let before = self.eases.get(&e.key).copied();
            let arriving = before.is_none() && shown && !snap;
            let from = before.or_else(|| e.enter.filter(|_| arriving).map(|enter| Ease { phased: e.phases.map(|phases| Phased { from: enter, phases, age: 0.0 }), ..Ease::at(enter, shade) }));
            let now = match from {
                Some(Ease { phased: Some(p), .. }) if !snap => {
                    let p = Phased { age: p.age + clock.dt, ..p };
                    let (lanes, _, done) = p.at(to);
                    let rest = |position: f32| Follower { position, velocity: 0.0 };
                    Ease { to: lanes.map(rest), shade: rest(shade), phased: (!done).then_some(p) }
                }
                Some(b) if !snap => Ease { to: std::array::from_fn(|i| spring.step(b.to[i], to[i], clock.dt)), shade: spring.step(b.shade, shade, clock.dt), phased: None },
                _ => Ease::at(to, shade),
            };
            moved |= before != Some(now);
            let rides = scene.transform(e.within).unwrap_or(Transform::IDENTITY);
            if e.shift {
                scene.set_transform(e.key, e.placed(rides, now.to.map(|f| f.position)));
                scene.set_nudge(e.key, Nudge::NONE);
            } else {
                scene.set_transform(e.key, rides);
                scene.set_nudge(e.key, now.nudge(to, shade));
            }
            kept.insert(e.key, now);
        }
        self.eases = kept;
        moved
    }

    #[expect(clippy::too_many_arguments, reason = "a ranking's step reads the picture, the clock and the rows just posed, and writes the scene")]
    fn rank<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, scene: &mut Scene, (posed, riders): (&HashMap<Key, (Transform, f32, f32)>, &HashMap<Key, Vec<Key>>), quiet: bool, spring: Spring) -> bool {
        let snap = clock.reduced || clock.reset;
        let cue = tokens.followers.rank_cue;
        let (show, fade) = (seconds(cue.show_ms), seconds(cue.fade_ms));
        let mut moved = false;
        let shown_before = !self.ranks.is_empty();
        let mut next = HashMap::with_capacity(picture.ranked.len());
        let mut lifts = Vec::with_capacity(picture.ranked.len());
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
            let away = (at.translate.y - (offset + target).round()).abs() >= 1.0;
            let arrived = before.is_none() && r.enter.is_some() && shown_before && !snap;
            let rising = r.lift && away && (arrived || before.as_ref().is_some_and(|p| p.rising));
            moved |= cued.is_some() || away;
            let lit = cued.map_or(0.0, |c| cue_opacity(c.age, show, fade));
            let up = cued.is_some_and(|c| c.up);
            let shown = |opacity: f32| Transform { translate: at.translate, scale: Point::new(1.0, 1.0), opacity: at.opacity * opacity };
            let marks = [(r.up, shown(if up { lit } else { 0.0 })), (r.down, shown(if up { 0.0 } else { lit })), (r.plate, shown(0.0))];
            for (key, t) in marks {
                scene.set_transform(key, t);
            }
            let layer = match picture.layers.get(&r.row) {
                Some(&y) => y,
                None if picture.layers.is_empty() => target,
                None => f32::INFINITY,
            };
            lifts.push((r.plate, at, rising, (at.translate.y, at.translate.y + r.reach, layer)));
            let mut slots: Vec<(Key, Transform)> = r.keys().filter_map(|key| posed.get(&key).map(|(t, ..)| (key, *t))).collect();
            let riding: Vec<(Key, Transform)> = r.keys().filter_map(|key| Some((riders.get(&key)?, posed.get(&key)?.0))).flat_map(|(keys, t)| keys.iter().map(move |&k| (k, t))).collect();
            slots.extend(riding);
            slots.extend(marks);
            let follower = self.glides.get(&r.row).copied().unwrap_or(Follower { position: target, velocity: 0.0 });
            next.insert(r.row, Placing { place: r.place, rising, cue: cued, leave: r.leave, offset, follower, slots });
        }
        let spans: Vec<(f32, f32, f32)> = lifts.iter().map(|&(.., span)| span).collect();
        for ((plate, at, rising, _), front) in lifts.into_iter().zip(in_front(&spans, cue.lift_overlap)) {
            if front || rising {
                scene.set_transform(plate, Transform { scale: Point::new(1.0, 1.0), ..at });
                moved = true;
            }
        }
        if snap {
            self.leaving.clear();
        } else {
            self.leaving.extend(self.ranks.drain().map(|(row, p)| Leaving { row, from: p.follower.position, to: p.leave.unwrap_or(p.follower.position), offset: p.offset, follower: p.follower, slots: p.slots }));
        }
        self.leaving.retain_mut(|l| {
            if next.contains_key(&l.row) {
                return false;
            }
            l.follower = spring.step(l.follower, l.to, clock.dt);
            let y = (l.offset + l.follower.position).round();
            let travel = l.to - l.from;
            let left = if travel.abs() < 1.0 { 0.0 } else { ((l.to - l.follower.position) / travel).clamp(0.0, 1.0) };
            let mut alive = false;
            for (key, t) in &l.slots {
                alive |= scene.set_transform(*key, Transform { translate: Point::new(t.translate.x, y), opacity: t.opacity * left, ..*t });
            }
            moved |= alive && left > 0.0;
            alive && left > 0.0
        });
        self.ranks = next;
        moved
    }
}

fn slid_to(scene: &mut Scene, s: &crate::out::Slide, now: &Slid) {
    let at = Point::new((s.offset.x + now.x.position).round(), (s.offset.y + now.y.position).round());
    scene.set_transform(s.key, Transform { translate: at, scale: Point::new(now.sx.position, now.sy.position), opacity: s.opacity });
}

pub fn seconds(ms: u32) -> f32 {
    Motion { duration_ms: ms, easing: Easing::None }.seconds()
}
