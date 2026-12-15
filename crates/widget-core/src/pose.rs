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
    target: f32,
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct Listed {
    target: f32,
    offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Arrival {
    age: f32,
    reach: Option<f32>,
    shown: f32,
}

#[derive(Clone, Copy, Debug)]
struct Departure {
    key: Key,
    from: Transform,
    age: f32,
    reach: Option<f32>,
    shown: f32,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    key: Key,
    at: f32,
    target: f32,
    offset: f32,
    transform: Transform,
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
    tied: HashSet<Key>,
    order_age: f32,
    reordered: bool,
    hour: Option<i32>,
    quick: f32,
    glide: (f32, f32),
    timing: Option<scene_style::RankCue>,
    listed: HashMap<Key, Listed>,
    offsets: Vec<u32>,
    arrivals: HashMap<Key, Arrival>,
    departures: Vec<Departure>,
    relaid: Option<f32>,
    pass: Option<f32>,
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

    pub fn pass_text(&mut self, opacity: f32) {
        self.pass = Some(opacity.clamp(0.0, 1.0));
    }

    pub fn due(&self) -> Option<f32> {
        let cue = self.timing?;
        let (show, fade) = (seconds(cue.show_ms), seconds(cue.fade_ms));
        let cues = self.ranks.values().filter_map(|p| p.cue).map(|c| if c.age >= fade && c.age < show { show - c.age } else { 0.0 });
        let leaving = (!self.leaving.is_empty() || !self.gone.is_empty() || !self.departures.is_empty() || !self.arrivals.is_empty() || self.relaid.is_some()).then_some(0.0);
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
        let was = self.hour;
        let jump = !snap && jumped(was, picture.hour, cue.jump_hour_count);
        self.hour = picture.hour.or(self.hour);
        self.quick = if snap {
            0.0
        } else if jump {
            quick_for
        } else {
            (self.quick - clock.dt).max(0.0)
        };
        let quick = self.quick > 0.0;
        let digits = if clock.playing && !snap && !quick { tokens.number_transition() } else { None };
        moved |= scene.advance_numbers(clock.dt, digits);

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
            let before: Vec<Option<f32>> = s.items.iter().map(|item| self.labels.get(&item.key).map(|f| f.position)).collect();
            let placed = s.placed_after(&wanted, &before);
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

        let listing: Vec<(Key, f32, f32)> = picture.moving.iter().filter(|m| m.glide).map(|m| (m.key, m.y, m.offset)).chain(picture.slides.iter().filter(|s| listed(s)).map(|s| (s.key, s.at.y, s.offset.y))).collect();
        let relay = !snap && !jump && !clock.playing && picture.hour.is_some() && picture.hour == was && self.reordered(&listing);
        let mut departures = std::mem::take(&mut self.departures);
        if snap || relay {
            self.arrivals.clear();
            let present: HashSet<Key> = listing.iter().map(|&(key, ..)| key).collect();
            let gone = self.listed.keys().copied().filter(|key| relay && !present.contains(key));
            let ended: Vec<Key> = departures.drain(..).map(|d| d.key).chain(self.leaving.drain(..).flat_map(|l| l.slots.into_iter().map(|(key, _)| key))).chain(gone).collect();
            scene.end_exits(ended);
        }
        let enter = tokens.motion.enter;
        self.relaid = if relay { Some(0.0) } else if snap { None } else { self.relaid.map(|age| age + clock.dt).filter(|&age| age < enter.seconds()) };
        let relaid = self.relaid.map_or(1.0, |age| enter.progress(age));

        let shown_before = !self.ranks.is_empty();
        let mut entering: HashMap<Key, f32> = HashMap::new();
        if shown_before && !snap && !relay {
            for r in picture.ranked.iter().filter(|r| !self.ranks.contains_key(&r.row)) {
                let Some(enter) = r.enter else { continue };
                for key in r.keys() {
                    entering.insert(key, enter);
                }
            }
        }
        if !snap && !relay && !jump && !self.listed.is_empty() {
            let kept = listing.iter().filter(|(key, ..)| self.listed.contains_key(key)).count();
            if kept < self.listed.len() {
                self.depart(picture, &listing, &mut departures, scene);
            }
            for &(key, _, offset) in listing.iter().filter(|_| kept < listing.len()) {
                if self.listed.contains_key(&key) || self.arrivals.contains_key(&key) || entering.contains_key(&key) || departures.iter().any(|d| d.key == key) || !self.offsets.contains(&offset.to_bits()) {
                    continue;
                }
                self.arrivals.insert(key, Arrival { age: 0.0, reach: None, shown: 0.0 });
            }
        }
        let rows: HashSet<Key> = picture.ranked.iter().flat_map(Ranked::keys).collect();
        let repaint = self.hold_order(picture, &rows, clock, settle, snap || quick || relay) && !snap && !quick;
        moved |= repaint;
        let mut posed: HashMap<Key, (Transform, f32, f32)> = HashMap::with_capacity(rows.len());

        let laid = snap || relay;
        let mut travel = 0.0_f32;
        let mut listed_now: Vec<Row> = Vec::with_capacity(listing.len());
        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        for m in &picture.moving {
            let target = self.order.get(&m.key).copied().unwrap_or(m.y);
            let y = if m.glide {
                let fresh = Follower { position: entering.get(&m.key).copied().unwrap_or(target), velocity: 0.0 };
                let before = self.glides.get(&m.key).copied().unwrap_or(fresh);
                if !entering.contains_key(&m.key) {
                    travel = travel.max((before.position - target).abs());
                }
                let f = self.glides.entry(m.key).or_insert(fresh);
                *f = if laid {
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
            if m.glide {
                listed_now.push(Row { key: m.key, at: y, target, offset: m.offset, transform });
            } else {
                scene.set_transform(m.key, transform);
            }
            if rows.contains(&m.key) {
                posed.insert(m.key, (transform, target, m.offset));
            }
        }
        self.glides.retain(|k, _| seen.contains(k));
        moved |= self.slide(picture, scene, (laid, glide, clock.dt), &mut travel, &mut listed_now);
        let remaining = listed_now.iter().filter(|r| !self.arrivals.contains_key(&r.key)).map(|r| (r.at - r.target).abs()).fold(0.0, f32::max);
        moved |= self.list(&listed_now, (relaid, clock.dt), (travel, remaining), tokens, &mut posed, scene);
        moved |= Self::leave(&mut departures, &listed_now, clock.dt, (travel, remaining), tokens, scene);
        self.departures = departures;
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
        moved |= self.rank(picture, clock, tokens, scene, (&posed, &riders), (snap || jump || relay, relay), spring);

        for p in &picture.pulses {
            let live = !clock.reduced && (clock.playing || !p.only_playing) && p.period > 0.0;
            scene.set_transform(p.key, Transform::IDENTITY.with_opacity(p.high));
            scene.set_wave(p.key, live.then(|| Wave::between(p.low, p.high, p.period).phased(p.phase)));
        }
        moved
    }

    fn slide<T>(&mut self, picture: &Picture<T>, scene: &mut Scene, (snap, spring, dt): (bool, Spring, f32), travel: &mut f32, rows: &mut Vec<Row>) -> bool {
        let mut moved = false;
        let at: HashMap<Key, Point> = picture.slides.iter().map(|s| (s.key, s.at)).collect();
        let (back, mut gone): (Vec<Gone>, Vec<Gone>) = std::mem::take(&mut self.gone).into_iter().partition(|g| at.contains_key(&g.slide.key));
        let back: HashMap<Key, Slid> = back.into_iter().map(|g| (g.slide.key, g.slid)).collect();
        let mut next = HashMap::with_capacity(picture.slides.len());
        for s in &picture.slides {
            let target = Slid::at(s.at, crate::out::UNSCALED);
            let fresh = s.enter.map_or(target, |(at, scale)| Slid::at(at, scale));
            let before = self.slides.get(&s.key).map(|&(slid, _)| slid).or_else(|| back.get(&s.key).copied()).unwrap_or(fresh);
            let row = listed(s);
            if row {
                *travel = travel.max((before.y.position - s.at.y).abs());
            }
            let now = if snap { target } else { before.step(&target, spring, dt) };
            moved |= before != now;
            next.insert(s.key, (now, *s));
            if row {
                rows.push(Row { key: s.key, at: now.y.position, target: s.at.y, offset: s.offset.y, transform: slid(s, &now) });
            } else {
                scene.set_transform(s.key, slid(s, &now));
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
            scene.set_transform(g.slide.key, slid(&g.slide, &now));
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

    fn reordered(&self, listing: &[(Key, f32, f32)]) -> bool {
        if !listing.iter().any(|(key, target, _)| self.listed.get(key).is_some_and(|l| a_pixel((l.target - target).abs()))) {
            return false;
        }
        let mut moves: Vec<(f32, f32)> = listing.iter().filter_map(|(key, target, _)| self.listed.get(key).map(|l| (l.target, *target))).collect();
        moves.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut highest = f32::NEG_INFINITY;
        let mut i = 0;
        while i < moves.len() {
            let start = moves[i].0;
            let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
            while i < moves.len() && !a_pixel(moves[i].0 - start) {
                low = low.min(moves[i].1);
                high = high.max(moves[i].1);
                i += 1;
            }
            if low < highest && a_pixel(highest - low) {
                return true;
            }
            highest = highest.max(high);
        }
        false
    }

    fn depart<T>(&self, picture: &Picture<T>, listing: &[(Key, f32, f32)], departures: &mut Vec<Departure>, scene: &mut Scene) {
        let present: HashSet<Key> = listing.iter().map(|&(key, ..)| key).collect();
        let sliding: HashSet<Key> = self.ranks.iter().filter(|(row, p)| p.leave.is_some() && !picture.ranked.iter().any(|r| r.row == **row)).flat_map(|(_, p)| p.slots.iter().map(|&(key, _)| key)).collect();
        let mut was: Vec<(Key, Listed)> = self.listed.iter().map(|(&key, &l)| (key, l)).collect();
        was.sort_by(|a, b| (a.1.offset + a.1.target).total_cmp(&(b.1.offset + b.1.target)));
        for &(key, _) in &was {
            if present.contains(&key) || sliding.contains(&key) || departures.iter().any(|d| d.key == key) || !scene.hold_exit(key) {
                continue;
            }
            let Some(from) = scene.transform(key) else { continue };
            departures.push(Departure { key, from, age: 0.0, reach: None, shown: 1.0 });
        }
    }

    fn list(&mut self, rows: &[Row], (relaid, dt): (f32, f32), (travel, remaining): (f32, f32), tokens: &Tokens, posed: &mut HashMap<Key, (Transform, f32, f32)>, scene: &mut Scene) -> bool {
        let enter = tokens.motion.enter;
        for a in self.arrivals.values_mut() {
            a.age += dt;
            let opened = travelled(*a.reach.get_or_insert(travel), remaining).unwrap_or(1.0);
            a.shown = a.shown.max(opened.min(enter.progress(a.age)));
        }
        let pass = self.pass.filter(|&p| p < 1.0 && rows.iter().any(|r| a_pixel((r.at - r.target).abs())));
        let dims = pass.map(|p| passing(&rows.iter().filter(|r| !self.arrivals.contains_key(&r.key)).copied().collect::<Vec<_>>(), p)).unwrap_or_default();
        for r in rows {
            let arrived = self.arrivals.get(&r.key).map_or(1.0, |a| a.shown);
            let t = Transform { opacity: r.transform.opacity * arrived * relaid * dims.get(&r.key).copied().unwrap_or(1.0), ..r.transform };
            scene.set_transform(r.key, t);
            if let Some(p) = posed.get_mut(&r.key) {
                p.0 = t;
            }
        }
        self.listed.clear();
        self.listed.extend(rows.iter().map(|r| (r.key, Listed { target: r.target, offset: r.offset })));
        self.offsets.clear();
        for r in rows {
            let bits = r.offset.to_bits();
            if !self.offsets.contains(&bits) {
                self.offsets.push(bits);
            }
        }
        let listed = &self.listed;
        self.arrivals.retain(|key, a| listed.contains_key(key) && a.shown < 1.0);
        !self.arrivals.is_empty() || self.relaid.is_some() || !dims.is_empty()
    }

    fn leave(departures: &mut Vec<Departure>, rows: &[Row], dt: f32, (travel, remaining): (f32, f32), tokens: &Tokens, scene: &mut Scene) -> bool {
        if departures.is_empty() {
            return false;
        }
        let exit = tokens.motion.exit;
        let mut ended = Vec::new();
        departures.retain_mut(|d| {
            if rows.iter().any(|r| r.key == d.key) || !scene.hold_exit(d.key) {
                return false;
            }
            d.age += dt;
            let open = travelled(*d.reach.get_or_insert(travel), remaining).map_or(1.0, |done| 1.0 - done);
            d.shown = d.shown.min((1.0 - exit.progress(d.age)).min(open));
            scene.set_transform(d.key, Transform { opacity: d.from.opacity * d.shown, ..d.from });
            if d.age >= exit.seconds() || d.shown <= 0.0 {
                ended.push(d.key);
                return false;
            }
            true
        });
        scene.end_exits(ended);
        true
    }

    fn hold_ties<T>(&mut self, picture: &Picture<T>, wanted: &mut HashMap<Key, f32>) {
        self.tied.clear();
        let mut placed: Vec<(&Ranked, f32)> = picture.ranked.iter().filter_map(|r| Some((r, *wanted.get(&r.row)?))).collect();
        placed.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut start = 0;
        while start < placed.len() {
            let tie = placed[start].0.tie;
            let end = start + 1 + placed[start + 1..].iter().take_while(|(r, _)| tie.is_some() && r.tie == tie).count();
            if end - start > 1 {
                let mut members = placed[start..end].to_vec();
                members.sort_by(|(a, ya), (b, yb)| self.order.get(&a.row).unwrap_or(ya).total_cmp(self.order.get(&b.row).unwrap_or(yb)));
                for ((r, y), &(_, slot)) in members.iter().zip(&placed[start..end]) {
                    self.tied.insert(r.row);
                    for key in r.keys() {
                        if let Some(at) = wanted.get_mut(&key) {
                            *at += slot - y;
                        }
                    }
                }
            }
            start = end;
        }
    }

    fn hold_order<T>(&mut self, picture: &Picture<T>, rows: &HashSet<Key>, clock: &Clock, settle: f32, fresh: bool) -> bool {
        let mut wanted: HashMap<Key, f32> = picture.moving.iter().filter(|m| rows.contains(&m.key)).map(|m| (m.key, m.y)).collect();
        if fresh {
            self.tied.clear();
        } else {
            self.hold_ties(picture, &mut wanted);
        }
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
    fn rank<T>(&mut self, picture: &Picture<T>, clock: &Clock, tokens: &Tokens, scene: &mut Scene, (posed, riders): (&HashMap<Key, (Transform, f32, f32)>, &HashMap<Key, Vec<Key>>), (quiet, laid): (bool, bool), spring: Spring) -> bool {
        let snap = clock.reduced || clock.reset;
        let cue = tokens.followers.rank_cue;
        let (show, fade) = (seconds(cue.show_ms), seconds(cue.fade_ms));
        let mut moved = false;
        let mut next = HashMap::with_capacity(picture.ranked.len());
        for r in &picture.ranked {
            let before = self.ranks.remove(&r.row);
            let cued = if quiet {
                None
            } else {
                let still = |p: &Placing| self.tied.contains(&r.row) && posed.get(&r.row).is_some_and(|&(_, target, _)| (target - p.target).abs() < 1.0);
                match &before {
                    Some(p) if p.place != r.place && !still(p) => Some(Cue { up: r.place < p.place, age: 0.0 }),
                    Some(p) => p.cue.map(|c| Cue { age: c.age + clock.dt, ..c }).filter(|c| c.age < show + fade),
                    None => None,
                }
            };
            let Some(&(at, target, offset)) = posed.get(&r.row) else { continue };
            let away = (at.translate.y - (offset + target).round()).abs() >= 1.0;
            moved |= cued.is_some() || away;
            let lit = cued.map_or(0.0, |c| cue_opacity(c.age, show, fade));
            let up = cued.is_some_and(|c| c.up);
            let shown = |opacity: f32| Transform { translate: at.translate, scale: Point::new(1.0, 1.0), opacity: at.opacity * opacity };
            let marks = [(r.up, shown(if up { lit } else { 0.0 })), (r.down, shown(if up { 0.0 } else { lit }))];
            for (key, t) in marks {
                scene.set_transform(key, t);
            }
            let mut slots: Vec<(Key, Transform)> = r.keys().filter_map(|key| posed.get(&key).map(|(t, ..)| (key, *t))).collect();
            let riding: Vec<(Key, Transform)> = r.keys().filter_map(|key| Some((riders.get(&key)?, posed.get(&key)?.0))).flat_map(|(keys, t)| keys.iter().map(move |&k| (k, t))).collect();
            slots.extend(riding);
            slots.extend(marks);
            let follower = self.glides.get(&r.row).copied().unwrap_or(Follower { position: target, velocity: 0.0 });
            next.insert(r.row, Placing { place: r.place, target, cue: cued, leave: r.leave, offset, follower, slots });
        }
        if snap {
            self.leaving.clear();
        } else if laid {
            scene.end_exits(self.ranks.drain().flat_map(|(_, p)| p.slots.into_iter().map(|(key, _)| key)).collect::<Vec<_>>());
        } else {
            self.leaving.extend(self.ranks.drain().filter(|(_, p)| p.leave.is_some()).map(|(row, p)| Leaving { row, from: p.follower.position, to: p.leave.unwrap_or(p.follower.position), offset: p.offset, follower: p.follower, slots: p.slots }));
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

fn slid(s: &crate::out::Slide, now: &Slid) -> Transform {
    let at = Point::new((s.offset.x + now.x.position).round(), (s.offset.y + now.y.position).round());
    Transform { translate: at, scale: Point::new(now.sx.position, now.sy.position), opacity: s.opacity }
}

fn listed(s: &crate::out::Slide) -> bool {
    s.enter.is_none() && s.leave.is_none() && s.at.x == 0.0 && s.offset.x == 0.0
}

fn a_pixel(distance: f32) -> bool {
    distance.round() >= 1.0
}

fn travelled(reach: f32, remaining: f32) -> Option<f32> {
    a_pixel(reach).then(|| if a_pixel(remaining) { (1.0 - remaining / reach).clamp(0.0, 1.0) } else { 1.0 })
}

fn passing(rows: &[Row], pass: f32) -> HashMap<Key, f32> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| (rows[a].offset + rows[a].target).total_cmp(&(rows[b].offset + rows[b].target)));
    let mut lines: Vec<(f32, f32, bool, Vec<Key>)> = Vec::new();
    for i in order {
        let r = &rows[i];
        let (target, at, away) = (r.offset + r.target, r.offset + r.at, a_pixel((r.at - r.target).abs()));
        match lines.last_mut() {
            Some(line) if !a_pixel(target - line.0) => {
                line.2 |= away;
                line.3.push(r.key);
            }
            _ => lines.push((target, at, away, vec![r.key])),
        }
    }
    let pitch = lines.iter().zip(lines.iter().skip(1)).map(|(a, b)| b.0 - a.0).fold(f32::INFINITY, f32::min);
    let mut dims = HashMap::new();
    if !pitch.is_finite() {
        return dims;
    }
    let mut across: Vec<usize> = (0..lines.len()).collect();
    across.sort_by(|&a, &b| lines[a].1.total_cmp(&lines[b].1));
    for (&first, &second) in across.iter().zip(across.iter().skip(1)) {
        let (a, b) = (&lines[first], &lines[second]);
        let apart = (a.1 - b.1).abs();
        if apart >= pitch || !(a.2 || b.2) {
            continue;
        }
        let behind = if a.0 > b.0 { a } else { b };
        let opacity = pass + (1.0 - pass) * (apart / pitch);
        for &key in &behind.3 {
            let dim = dims.entry(key).or_insert(1.0_f32);
            *dim = dim.min(opacity);
        }
    }
    dims
}

pub fn tie_of(shown: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    shown.hash(&mut h);
    h.finish()
}

pub fn seconds(ms: u32) -> f32 {
    Motion { duration_ms: ms, easing: Easing::None }.seconds()
}

#[cfg(test)]
mod tests {
    use scene_marks::{Color, Fades, Key, Rect, RectStyle, Scene};
    use scene_style::{Mode, Scale, Theme, Tokens};

    use super::{Clock, Pose};
    use crate::out::{Moving, Out, Picture};

    const PITCH: f32 = 20.0;
    const HALF_PIXEL: f32 = 0.5 / PITCH;

    fn tokens() -> Tokens {
        Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE)
    }

    fn row(name: &str) -> Key {
        Key::of(("row", name))
    }

    fn rows(hour: i32, places: &[(&str, u32)]) -> (scene_marks::Build, Picture<()>) {
        let mut out: Out<()> = Out::new();
        out.clock(hour);
        for &(name, place) in places {
            out.moving(Moving { key: row(name), x: 0.0, y: place as f32 * PITCH, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
            out.b.rect(row(name).child("text"), Rect::new(0.0, 0.0, 10.0, 10.0), &RectStyle::fill(Color::TRANSPARENT));
        }
        out.finish()
    }

    const TICK: Clock = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    const PAUSED: Clock = Clock { playing: false, ..TICK };

    struct Shown {
        scene: Scene,
        pose: Pose,
        tokens: Tokens,
    }

    impl Shown {
        fn new(places: &[(&str, u32)]) -> Self {
            let mut shown = Shown { scene: Scene::new(), pose: Pose::new(), tokens: tokens() };
            shown.show(10, places, &Clock::still(0.0), Fades::NONE);
            shown
        }

        fn show(&mut self, hour: i32, places: &[(&str, u32)], clock: &Clock, fades: Fades) -> Picture<()> {
            let (b, p) = rows(hour, places);
            self.scene.reconcile(b, fades);
            self.scene.advance(clock.dt);
            self.pose.apply(&p, clock, &self.tokens, &mut self.scene);
            p
        }

        fn again(&mut self, picture: &Picture<()>, clock: &Clock) {
            self.scene.advance(clock.dt);
            self.pose.apply(picture, clock, &self.tokens, &mut self.scene);
        }

        fn y(&self, name: &str) -> f32 {
            self.scene.transform(row(name)).map_or(f32::NAN, |t| t.translate.y)
        }

        fn opacity(&self, name: &str) -> f32 {
            self.scene.transform(row(name)).map_or(0.0, |t| t.opacity)
        }
    }

    #[test]
    fn a_new_order_at_the_same_hour_is_laid_out_at_once_and_fades_in_while_a_new_hour_glides() {
        let mut s = Shown::new(&[("a", 0), ("b", 1), ("c", 2)]);
        let sorted = s.show(10, &[("c", 0), ("b", 1), ("a", 2)], &PAUSED, Fades::NONE);
        assert_eq!((s.y("c"), s.y("b"), s.y("a")), (0.0, 20.0, 40.0), "a re-sort puts every row in its new place in the same frame, so no rows pass through each other");
        assert!(s.opacity("a") < 0.5 && s.opacity("c") < 0.5, "and the list fades in at its new order");
        let enter = s.tokens.motion.enter.seconds();
        let mut waited = 0.0;
        while waited < enter + TICK.dt {
            s.again(&sorted, &PAUSED);
            waited += TICK.dt;
        }
        assert_eq!((s.opacity("a"), s.opacity("b"), s.opacity("c")), (1.0, 1.0, 1.0));
        s.show(11, &[("a", 0), ("b", 1), ("c", 2)], &TICK, Fades::NONE);
        assert!(s.y("a") > 0.0 && s.y("a") < 40.0, "a rank change while playing glides: {}", s.y("a"));
        assert_eq!(s.opacity("a"), 1.0, "and is not faded");
    }

    #[test]
    fn a_row_entering_a_list_fades_in_while_the_rows_below_open_its_gap() {
        let mut s = Shown::new(&[("a", 0), ("b", 1), ("c", 2)]);
        s.pose.pass_text(0.3);
        let grown = s.show(11, &[("new", 0), ("a", 1), ("b", 2), ("c", 3)], &TICK, Fades::NONE);
        assert_eq!(s.y("new"), 0.0, "the new row takes its own place");
        let (mut shown, mut seen_while_opening) = (0.0_f32, false);
        for frame in 0..120 {
            let opened = (s.y("a") / PITCH).clamp(0.0, 1.0);
            assert!(s.opacity("new") <= opened + HALF_PIXEL, "frame {frame}: the new row is never stronger than its gap is open: {} at {opened}", s.opacity("new"));
            assert!(s.opacity("new") >= shown, "frame {frame}: and only fades in");
            assert_eq!(s.opacity("a"), 1.0, "frame {frame}: the rows making room are not passing anything, so they keep full ink");
            seen_while_opening |= s.opacity("new") > 0.0 && opened < 0.9;
            shown = s.opacity("new");
            s.again(&grown, &TICK);
        }
        assert!(seen_while_opening, "the new row is fading in while its gap opens, so no blank band waits for it");
        assert_eq!((s.opacity("new"), s.y("a")), (1.0, PITCH), "and it is whole once the gap is open");
    }

    #[test]
    fn a_row_leaving_a_list_fades_where_it_was_while_the_rows_below_close_its_gap() {
        let mut s = Shown::new(&[("a", 0), ("b", 1), ("c", 2)]);
        let fades = Fades { enter: 0.0, exit: 1.0 };
        let shrunk = s.show(11, &[("a", 0), ("c", 1)], &TICK, fades);
        let exit = s.tokens.motion.exit.seconds();
        let (mut faded, mut frames, mut closing) = (1.0_f32, 0, false);
        while s.scene.transform(row("b")).is_some() && frames < 120 {
            assert_eq!(s.y("b"), 20.0, "the leaving row fades in its own place");
            assert!(s.opacity("b") <= faded, "and it only fades");
            assert!(s.opacity("b") <= 1.0 - (40.0 - s.y("c")) / PITCH + HALF_PIXEL, "never stronger than its gap is still open: {} with c at {}", s.opacity("b"), s.y("c"));
            closing |= s.y("c") < 40.0 && s.opacity("b") > 0.0;
            faded = s.opacity("b");
            s.again(&shrunk, &TICK);
            frames += 1;
        }
        assert!(closing, "the row below moves up while the leaving row fades");
        assert!(frames as f32 * TICK.dt <= exit + TICK.dt * 1.5, "it fades within the exit motion: {frames} frames for {exit} s");
        for _ in 0..90 {
            s.again(&shrunk, &TICK);
        }
        assert_eq!(s.scene.transform(row("b")), None, "the leaving row is gone once it has faded");
        assert!((s.y("c") - 20.0).abs() < 1.0, "and the gap is closed: {}", s.y("c"));
    }

    #[test]
    fn a_row_moving_into_the_place_of_a_leaving_row_moves_at_once_while_both_fade() {
        let mut s = Shown::new(&[("a", 0), ("b", 1), ("c", 2)]);
        let fades = Fades { enter: 0.0, exit: 1.0 };
        let changed = s.show(11, &[("new", 0), ("a", 1), ("c", 2)], &TICK, fades);
        s.again(&changed, &TICK);
        assert!(s.y("a") > 0.0, "the row above sets off for the leaving row's place at once: {}", s.y("a"));
        for frame in 0..120 {
            let moved = (s.y("a") / PITCH).clamp(0.0, 1.0);
            assert!(s.opacity("new") <= moved + HALF_PIXEL, "frame {frame}: the new row fades in only as fast as its place empties: {} at {moved}", s.opacity("new"));
            if s.scene.transform(row("b")).is_some() {
                assert!(s.opacity("b") <= 1.0 - moved + HALF_PIXEL, "frame {frame}: the leaving row fades as its place fills: {} at {moved}", s.opacity("b"));
            }
            s.again(&changed, &TICK);
        }
        assert!((s.y("a") - 20.0).abs() < 1.0 && s.opacity("new") == 1.0 && s.scene.transform(row("b")).is_none(), "then every row is in place: {} {}", s.y("a"), s.opacity("new"));
    }

    #[test]
    fn a_gliding_row_draws_at_the_pass_opacity_while_it_passes_behind_another() {
        let mut s = Shown::new(&[("a", 0), ("b", 1)]);
        s.pose.pass_text(0.3);
        let swapped = s.show(11, &[("b", 0), ("a", 1)], &TICK, Fades::NONE);
        let mut dimmed = 0;
        for _ in 0..90 {
            let apart = (s.y("a") - s.y("b")).abs();
            assert_eq!(s.opacity("b"), 1.0, "the row taking the better place is drawn in front at full ink");
            if apart < PITCH * 0.5 {
                assert!(s.opacity("a") < 0.7, "the row passing behind it is quiet while they overlap: {} at {apart} apart", s.opacity("a"));
                dimmed += 1;
            }
            s.again(&swapped, &TICK);
        }
        assert!(dimmed > 0);
        assert_eq!(s.opacity("a"), 1.0, "and full again once they have parted");
    }
}
