use widget_data::hash::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{ArtId, ArtSize, BandEdges, Build, ClipId, GroupEnd, Key, KeyMap, Node, NodeId, Point, Reach, Rect, SceneBuilder, SlotId, Stamp, Transform, Tween};

use crate::art::ArtAtlas;
use crate::body::Action;
use crate::frame::FrameControl;
use crate::project::{Domain, Projection, Stack};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target<T> {
    Frame(FrameControl),
    Action(Action),
    Body(T),
}

pub(crate) fn hit_key<T: Hash>(target: &Target<T>) -> Key {
    Key::of(("hit", target))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AxisKey(pub Key);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub key: AxisKey,
    pub span: f32,
    pub target: f32,
    pub data: Tween<f32>,
}

impl Axis {
    pub(crate) fn scale_at(&self, shown: f32) -> f32 {
        if shown > 0.0 { self.span / shown } else { 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    pub key: Key,
    pub x: f32,
    pub y: f32,
    pub offset: f32,
    pub glide: bool,
    pub axis: Option<(AxisKey, f32)>,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    pub key: Key,
    pub listed: bool,
    pub at: Point,
    pub offset: Point,
    pub enter: Option<(Point, Point)>,
    pub leave: Option<Leave>,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leave {
    pub x: Option<Exit>,
    pub y: Option<Exit>,
    pub fit: Option<Fit>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: Point,
    pub content: Rect,
}

impl Fit {
    pub fn rests(&self, sx: f32, sy: f32) -> bool {
        let c = self.content;
        (sx - self.scale.x).abs() * c.x0.abs().max(c.x1.abs()) < 1.0 && (sy - self.scale.y).abs() * c.y0.abs().max(c.y1.abs()) < 1.0
    }
}

impl Leave {
    pub fn into_rect(member: Key, rect: Rect, content: Rect) -> Self {
        let (at, scale) = fitted(rect, content);
        let exit = |to| Some(Exit { member, to, along: None });
        Self { x: exit(at.x), y: exit(at.y), fit: Some(Fit { scale, content }) }
    }
}

fn fitted(rect: Rect, content: Rect) -> (Point, Point) {
    let scale = Point::new(if content.width() > 0.0 { rect.width() / content.width() } else { 1.0 }, if content.height() > 0.0 { rect.height() / content.height() } else { 1.0 });
    (Point::new(rect.x0 - content.x0 * scale.x, rect.y0 - content.y0 * scale.y), scale)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub member: Key,
    pub to: f32,
    pub along: Option<Key>,
}

pub const UNSCALED: Point = Point { x: 1.0, y: 1.0 };

impl Slide {
    pub fn row(key: Key, y: f32, offset: f32) -> Self {
        Self { key, listed: true, at: Point::new(0.0, y), offset: Point::new(0.0, offset), enter: None, leave: None, opacity: 1.0 }
    }

    pub fn growing(key: Key, from: Rect, to: Rect) -> Self {
        Self { key, listed: false, at: Point::new(0.0, 0.0), offset: Point::new(0.0, 0.0), enter: Some(fitted(from, to)), leave: None, opacity: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ranked {
    pub row: Key,
    pub with: (Option<Key>, Option<Key>),
    pub place: u32,
    pub enter: Option<f32>,
    pub leave: Option<f32>,
    pub up: Key,
    pub down: Key,
    pub tie: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RowClip {
    pub row: Key,
    pub id: ClipId,
    pub viewport: Rect,
    pub height: f32,
    pub bar: Option<(ClipId, f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankedSlots {
    pub up: SlotId,
    pub down: SlotId,
}

impl Ranked {
    pub fn keys(&self) -> impl Iterator<Item = Key> {
        [Some(self.row), self.with.0, self.with.1].into_iter().flatten()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length {
    pub key: Key,
    pub length: Tween<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eased {
    pub key: Key,
    pub within: Key,
    pub to: Tween<scene_marks::Lanes>,
    pub shade: Tween<f32>,
    pub shift: bool,
    pub enter: Option<scene_marks::Lanes>,
    pub phases: Option<Phases>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phases {
    pub via: scene_marks::Lanes,
    pub tint: scene_marks::Tint,
    pub tint_first: bool,
    pub first: scene_style::Motion,
    pub second: scene_style::Motion,
}

impl Eased {
    pub fn rect(key: Key, within: Key, rect: Tween<Rect>) -> Self {
        Self { key, within, to: rect.map(Rect::to_array), shade: Tween::from(0.0), shift: false, enter: None, phases: None }
    }

    pub fn sector(key: Key, within: Key, radii: (f32, f32), angles: Tween<(f32, f32)>) -> Self {
        Self { key, within, to: angles.map(|(a0, a1)| [radii.0, radii.1, a0, a1]), shade: Tween::from(0.0), shift: false, enter: None, phases: None }
    }

    pub fn band(key: Key, within: Key, edges: Tween<BandEdges>) -> Self {
        Self { key, within, to: edges.map(|e| [e.a0, e.a1, e.b0, e.b1]), shade: Tween::from(0.0), shift: false, enter: None, phases: None }
    }

    pub fn shade(key: Key, within: Key, t: Tween<f32>) -> Self {
        Self { key, within, to: Tween::from([0.0; scene_marks::NUDGE_LANES]), shade: t, shift: false, enter: None, phases: None }
    }

    pub fn shift(key: Key, within: Key, at: Tween<Point>) -> Self {
        Self { key, within, to: at.map(|p| [p.x, p.y, 1.0, 1.0]), shade: Tween::from(0.0), shift: true, enter: None, phases: None }
    }

    pub fn flip(key: Key, within: Key, about: Point, vertical: f32) -> Self {
        Self { key, within, to: Tween::from([about.x, about.y, 1.0, vertical]), shade: Tween::from(0.0), shift: true, enter: None, phases: None }
    }

    pub fn entering(self, from: Option<Rect>) -> Self {
        Self { enter: from.map(Rect::to_array), ..self }
    }

    pub fn phased(self, phases: Option<Phases>) -> Self {
        Self { phases, ..self }
    }

    pub fn placed(&self, rides: Transform, lanes: scene_marks::Lanes) -> Transform {
        let [x, y, sx, sy] = lanes;
        let [fx, fy, ..] = self.to.from;
        let (tx, ty) = (x - fx * sx, y - fy * sy);
        Transform {
            translate: Point::new(rides.translate.x + tx * rides.scale.x, rides.translate.y + ty * rides.scale.y),
            scale: Point::new(rides.scale.x * sx, rides.scale.y * sy),
            opacity: rides.opacity,
        }
    }

    pub fn at(&self, fraction: f32) -> (scene_marks::Lanes, f32) {
        let lerp = |a: f32, b: f32| a + (b - a) * fraction;
        (std::array::from_fn(|i| lerp(self.to.from[i], self.to.to[i])), lerp(self.shade.from, self.shade.to))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickLabel {
    pub key: Key,
    pub at: f32,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ticks {
    pub axis: AxisKey,
    pub origin: f32,
    pub sign: f32,
    pub gap: f32,
    pub reach: f32,
    pub labels: Vec<TickLabel>,
    pub opacity: f32,
}

impl Ticks {
    pub fn placed(&self, scale: f32, shown: f32) -> Vec<Option<f32>> {
        let end = self.origin + self.sign * (shown * scale + self.reach.max(0.0));
        let (lo, hi) = (self.origin.min(end), self.origin.max(end));
        let mut free = f32::NEG_INFINITY;
        let mut out = vec![None; self.labels.len()];
        let mut order: Vec<usize> = (0..self.labels.len()).collect();
        order.sort_by(|&a, &b| (self.sign * self.labels[a].at).total_cmp(&(self.sign * self.labels[b].at)));
        for i in order {
            let l = &self.labels[i];
            if l.at > shown || l.at < 0.0 {
                continue;
            }
            let x = self.origin + self.sign * l.at * scale;
            let left = (x - f32::midpoint(l.width, 0.0)).clamp(lo, (hi - l.width).max(lo)).round();
            if left < free {
                continue;
            }
            free = left + l.width + self.gap;
            out[i] = Some(left);
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    pub key: Key,
    pub low: f32,
    pub high: f32,
    pub period: f32,
    pub phase: f32,
    pub only_playing: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wants {
    pub art: Vec<(Arc<str>, ArtSize)>,
    pub wake_ms: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct DrawnArt {
    handle: Arc<str>,
    size: ArtSize,
    sprite: Option<ArtId>,
    shown: bool,
    wanted: bool,
}

impl DrawnArt {
    fn moved(&self, atlas: &dyn ArtAtlas) -> bool {
        atlas.sprite(&self.handle, self.size) != self.sprite
    }
}

#[derive(Clone, Debug)]
pub struct Picture<T> {
    pub targets: HashMap<Key, Target<T>>,
    pub moving: Vec<Moving>,
    pub slides: Vec<Slide>,
    pub lengths: Vec<Length>,
    pub eased: Vec<Eased>,
    pub ticks: Vec<Ticks>,
    pub ranked: Vec<Ranked>,
    pub(crate) row_clips: Vec<RowClip>,
    pub axes: Vec<Axis>,
    pub pulses: Vec<Pulse>,
    pub domains: Vec<Domain>,
    pub projections: Vec<Projection>,
    pub stacks: Vec<Stack>,
    pub layers: HashMap<Key, f32>,
    pub painted: Vec<Vec<(Key, f32)>>,
    pub glide: Option<f32>,
    pub(crate) level: Option<RingLevel>,
    pub(crate) partition: Option<Key>,
    art: Vec<DrawnArt>,
    wished: HashSet<(Arc<str>, ArtSize)>,
    pub wants: Wants,
    pub hour: Option<i32>,
    pub members: HashSet<Key>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RingLevel {
    pub path: Key,
    pub source: Option<[Key; 2]>,
    pub labels: Key,
}

pub(crate) fn paint_order(rows: &[(Key, f32)], layers: &HashMap<Key, f32>) -> Vec<usize> {
    let mut order: Vec<(bool, f32, usize)> = rows
        .iter()
        .enumerate()
        .map(|(i, &(key, top))| match layers.get(&key) {
            Some(&y) => (true, y, i),
            None => (layers.is_empty(), top, i),
        })
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));
    order.into_iter().map(|(.., i)| i).collect()
}

impl<T> Default for Picture<T> {
    fn default() -> Self {
        Self {
            targets: HashMap::default(),
            moving: Vec::new(),
            slides: Vec::new(),
            lengths: Vec::new(),
            eased: Vec::new(),
            ticks: Vec::new(),
            ranked: Vec::new(),
            row_clips: Vec::new(),
            axes: Vec::new(),
            pulses: Vec::new(),
            domains: Vec::new(),
            projections: Vec::new(),
            stacks: Vec::new(),
            layers: HashMap::default(),
            painted: Vec::new(),
            glide: None,
            level: None,
            partition: None,
            art: Vec::new(),
            wished: HashSet::default(),
            wants: Wants::default(),
            members: HashSet::default(),
            hour: None,
        }
    }
}

impl<T: Clone> Picture<T> {
    pub fn target(&self, key: Key) -> Option<Target<T>> {
        self.targets.get(&key).cloned()
    }
}

#[derive(Clone, Debug)]
enum Declaration {
    Moving(Moving),
    Slide(Slide),
    Length(Length),
    Eased(Eased),
    Ticks(Ticks),
    Ranked(Ranked),
    Pulse(Pulse),
    Axis(Axis),
    Domain(Domain),
    Projection(Projection),
    Stack(Stack),
    Layered(Vec<(Key, f32)>),
    Glide(f32),
    Art(DrawnArt),
    Wake(u32),
    Clock(i32),
}

impl<T> Picture<T> {
    fn land(&mut self, dim: f32, d: Declaration) {
        match d {
            Declaration::Moving(m) => self.moving.push(Moving { opacity: m.opacity * dim, ..m }),
            Declaration::Slide(s) => self.slides.push(Slide { opacity: s.opacity * dim, ..s }),
            Declaration::Length(l) => self.lengths.push(l),
            Declaration::Eased(e) => self.eased.push(e),
            Declaration::Ticks(t) => self.ticks.push(Ticks { opacity: t.opacity * dim, ..t }),
            Declaration::Ranked(r) => self.ranked.push(r),
            Declaration::Pulse(p) => self.pulses.push(Pulse { low: p.low * dim, high: p.high * dim, ..p }),
            Declaration::Axis(a) => {
                self.axes.retain(|x| x.key != a.key);
                self.axes.push(a);
            }
            Declaration::Domain(d) => {
                self.domains.retain(|x| x.key != d.key);
                self.domains.push(d);
            }
            Declaration::Projection(p) => self.projections.push(Projection { opacity: p.opacity * dim, ..p }),
            Declaration::Stack(s) => self.stacks.push(Stack { opacity: s.opacity * dim, ..s }),
            Declaration::Layered(rows) => self.painted.push(rows),
            Declaration::Glide(seconds) => self.glide = Some(self.glide.map_or(seconds, |s| s.max(seconds))),
            Declaration::Art(art) => {
                let wish = (Arc::clone(&art.handle), art.size);
                if art.wanted && self.wished.insert(wish.clone()) {
                    self.wants.art.push(wish);
                }
                self.art.push(art);
            }
            Declaration::Wake(ms) => self.wants.wake_ms = Some(self.wants.wake_ms.map_or(ms, |m| m.min(ms))),
            Declaration::Clock(hour) => self.hour = Some(hour),
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            moving: self.moving.len(),
            slides: self.slides.len(),
            lengths: self.lengths.len(),
            eased: self.eased.len(),
            ticks: self.ticks.len(),
            ranked: self.ranked.len(),
            pulses: self.pulses.len(),
            projections: self.projections.len(),
            stacks: self.stacks.len(),
            painted: self.painted.len(),
            art: self.art.len(),
            wanted: self.wants.art.len(),
            wake_ms: self.wants.wake_ms,
            hour: self.hour,
        }
    }

    fn undo(&mut self, mark: &Mark, replaced: impl Iterator<Item = Replaced<T>>) {
        self.moving.truncate(mark.moving);
        self.slides.truncate(mark.slides);
        self.lengths.truncate(mark.lengths);
        self.eased.truncate(mark.eased);
        self.ticks.truncate(mark.ticks);
        self.ranked.truncate(mark.ranked);
        self.hour = mark.hour;
        self.pulses.truncate(mark.pulses);
        self.projections.truncate(mark.projections);
        self.stacks.truncate(mark.stacks);
        self.painted.truncate(mark.painted);
        self.art.truncate(mark.art);
        for wish in self.wants.art.drain(mark.wanted..) {
            self.wished.remove(&wish);
        }
        self.wants.wake_ms = mark.wake_ms;
        for r in replaced {
            match r {
                Replaced::Axis(key, before) => {
                    self.axes.retain(|a| a.key != key);
                    if let Some((i, a)) = before {
                        self.axes.insert(i.min(self.axes.len()), a);
                    }
                }
                Replaced::Domain(key, before) => {
                    self.domains.retain(|d| d.key != key);
                    if let Some((i, d)) = before {
                        self.domains.insert(i.min(self.domains.len()), d);
                    }
                }
                Replaced::Target(key, before) => match before {
                    Some(t) => {
                        self.targets.insert(key, t);
                    }
                    None => {
                        self.targets.remove(&key);
                    }
                },
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Mark {
    moving: usize,
    slides: usize,
    lengths: usize,
    eased: usize,
    ticks: usize,
    ranked: usize,
    pulses: usize,
    projections: usize,
    stacks: usize,
    painted: usize,
    art: usize,
    wanted: usize,
    wake_ms: Option<u32>,
    hour: Option<i32>,
}

#[derive(Clone, Debug)]
enum Replaced<T> {
    Axis(AxisKey, Option<(usize, Axis)>),
    Domain(AxisKey, Option<(usize, Domain)>),
    Target(Key, Option<Target<T>>),
}

#[derive(Clone, Debug, Default)]
struct Replay {
    declared: Vec<Declaration>,
    seen: u32,
}

pub struct Out<T> {
    pub b: SceneBuilder,
    picture: Picture<T>,
    root: Option<Key>,
    body: Option<Key>,
    dim: f32,
    groups: KeyMap<Replay>,
    capture: Option<Replay>,
    mark: Mark,
    root_mark: Option<Key>,
    replaced: Vec<Replaced<T>>,
    step: u32,
    touched: usize,
    pub(crate) foot_words: Vec<(String, scene_style::TypeStyle, scene_marks::ShapedText)>,
    pub(crate) lit: Option<crate::states::Lit>,
    pub(crate) subject: Option<crate::icons::Icon>,
    pub(crate) rails: Vec<crate::list::Rail>,
    pub(crate) rail_edge: Option<(f32, f32)>,
}

impl<T: Hash + Clone> Default for Out<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Hash + Clone> Out<T> {
    pub fn new() -> Self {
        Self {
            b: SceneBuilder::new(),
            picture: Picture::default(),
            root: None,
            body: None,
            dim: 1.0,
            groups: KeyMap::default(),
            capture: None,
            mark: Mark::default(),
            root_mark: None,
            replaced: Vec::new(),
            step: 0,
            touched: 0,
            foot_words: Vec::new(),
            lit: None,
            subject: None,
            rails: Vec::new(), rail_edge: None,
        }
    }

    pub(crate) fn hold(&mut self, held: impl Iterator<Item = (Key, f32)>) {
        self.picture.layers.clear();
        self.picture.layers.extend(held);
    }

    pub fn layered(&mut self, rows: impl IntoIterator<Item = (Key, f32)>) -> Vec<usize> {
        let rows: Vec<(Key, f32)> = rows.into_iter().collect();
        let order = paint_order(&rows, &self.picture.layers);
        self.record(Declaration::Layered(rows));
        order
    }

    pub fn begin(&mut self) {
        self.b.clear();
        self.rails.clear();
        let p = &mut self.picture;
        p.moving.clear();
        p.slides.clear();
        p.lengths.clear();
        p.eased.clear();
        p.ticks.clear();
        p.ranked.clear();
        p.row_clips.clear();
        p.hour = None;
        p.axes.clear();
        p.pulses.clear();
        p.domains.clear();
        p.projections.clear();
        p.stacks.clear();
        p.layers.clear();
        p.painted.clear();
        p.glide = None;
        p.level = None;
        p.partition = None;
        p.art.clear();
        p.wished.clear();
        p.wants.art.clear();
        p.members.clear();
        p.wants.wake_ms = None;
        self.body = None;
        self.dim = 1.0;
        self.capture = None;
        if self.groups.len() > self.touched + self.touched {
            let step = self.step;
            self.groups.retain(|_, r| r.seen == step);
        }
        self.step = self.step.wrapping_add(1);
        self.touched = 0;
    }

    pub fn forget(&mut self) {
        self.b.forget();
        self.groups.clear();
        self.root = None;
        self.foot_words.clear();
    }

    pub fn group(&mut self, key: Key, stamp: Stamp, draw: impl FnOnce(&mut Self)) {
        self.touched += 1;
        if self.b.group(key, stamp) {
            let mut replay = self.groups.remove(&key).expect("a kept group was drawn through Out::group last step");
            for d in &replay.declared {
                if let Declaration::Clock(hour) = d {
                    self.b.clock(*hour);
                }
                self.picture.land(self.dim, d.clone());
            }
            replay.seen = self.step;
            self.groups.insert(key, replay);
            return;
        }
        let again = self.groups.get(&key).is_some_and(|r| r.seen == self.step);
        let mut replay = if again { Replay::default() } else { self.groups.remove(&key).unwrap_or_default() };
        replay.declared.clear();
        self.capture = Some(replay);
        self.mark = self.picture.mark();
        self.root_mark = self.root;
        self.replaced.clear();
        draw(self);
        let end = self.b.end_group();
        let mut replay = self.capture.take().expect("group capture");
        match end {
            GroupEnd::Built => {
                replay.seen = self.step;
                self.groups.insert(key, replay);
            }
            GroupEnd::Dropped => {
                let mark = self.mark;
                self.picture.undo(&mark, self.replaced.drain(..).rev());
                self.root = self.root_mark;
            }
        }
    }

    pub fn picture(&self) -> &Picture<T> {
        &self.picture
    }

    pub(crate) fn retain_targets(&mut self, live: impl Fn(&Key) -> bool) {
        self.picture.targets.retain(|k, _| live(k));
    }

    pub(crate) fn target_count(&self) -> usize {
        self.picture.targets.len()
    }

    pub fn root(&self) -> Option<Key> {
        self.root
    }

    pub fn set_root(&mut self, root: Key) {
        self.root = Some(root);
    }

    pub fn clock(&mut self, hour: i32) {
        self.record(Declaration::Clock(hour));
        self.b.clock(hour);
    }

    pub fn node(&mut self, node: Node) -> NodeId {
        match (node.parent, self.root) {
            (None, Some(root)) => self.b.node_in(node, root),
            _ => self.b.node(node),
        }
    }

    fn hit_any(&mut self, target: Target<T>, rect: impl Into<Tween<Rect>>) -> Key {
        let key = hit_key(&target);
        self.b.hit_area(key, rect);
        self.claim(key, target)
    }

    fn claim(&mut self, key: Key, target: Target<T>) -> Key {
        let before = self.picture.targets.insert(key, target);
        if self.capture.is_some() {
            self.replaced.push(Replaced::Target(key, before));
        }
        key
    }

    pub fn owned(&mut self, target: T, reach: Reach, draw: impl FnOnce(&mut Self)) -> Key {
        self.owned_target(Target::Body(target), reach, draw)
    }

    pub fn owned_target(&mut self, target: Target<T>, reach: Reach, draw: impl FnOnce(&mut Self)) -> Key {
        let key = hit_key(&target);
        let before = self.b.own(Some((key, reach)));
        draw(self);
        self.b.own(before);
        self.claim(key, target)
    }

    pub fn area(&mut self, target: T, rect: impl Into<Tween<Rect>>) -> Key {
        self.hit_any(Target::Body(target), rect)
    }

    pub fn hit_frame(&mut self, control: FrameControl, rect: Rect) -> Key {
        self.hit_any(Target::Frame(control), rect)
    }

    pub(crate) fn hit_action(&mut self, action: Action, rect: Rect) -> Key {
        self.hit_any(Target::Action(action), rect)
    }

    fn record(&mut self, d: Declaration) {
        if let Some(c) = &mut self.capture {
            c.declared.push(d.clone());
            let p = &self.picture;
            match &d {
                Declaration::Axis(a) => self.replaced.push(Replaced::Axis(a.key, p.axes.iter().position(|x| x.key == a.key).map(|i| (i, p.axes[i])))),
                Declaration::Domain(n) => self.replaced.push(Replaced::Domain(n.key, p.domains.iter().position(|x| x.key == n.key).map(|i| (i, p.domains[i].clone())))),
                _ => {}
            }
        }
        self.picture.land(self.dim, d);
    }

    pub fn axis(&mut self, axis: Axis) {
        self.record(Declaration::Axis(axis));
    }

    pub(crate) fn begin_body(&mut self, dim: f32) {
        self.dim = dim;
        let key = Key::of("body");
        self.moving(Moving { key, x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
        self.body = Some(key);
    }

    pub fn moving(&mut self, moving: Moving) -> SlotId {
        self.record(Declaration::Moving(moving));
        let moving = Moving { opacity: moving.opacity * self.dim, ..moving };
        let scale = match moving.axis {
            Some((key, sign)) => {
                let axis = self.picture.axes.iter().find(|a| a.key == key).copied();
                axis.map_or(0.0, |a| sign * a.scale_at(a.target.max(a.data.from).max(a.data.to)))
            }
            None => 1.0,
        };
        let transform = Transform {
            translate: Point::new(moving.x, moving.offset + moving.y),
            scale: Point::new(scale, 1.0),
            opacity: moving.opacity,
        };
        let slot = self.b.slot(moving.key, transform);
        self.b.set_slot(slot);
        slot
    }

    pub fn slide(&mut self, slide: Slide) -> SlotId {
        self.record(Declaration::Slide(slide));
        let transform = Transform { translate: Point::new(slide.offset.x + slide.at.x, slide.offset.y + slide.at.y), scale: UNSCALED, opacity: slide.opacity * self.dim };
        let slot = self.b.slot(slide.key, transform);
        self.b.set_slot(slot);
        slot
    }

    pub fn glide(&mut self, seconds: f32) {
        self.record(Declaration::Glide(seconds));
    }

    pub fn ring_level(&mut self, path: Key, source: Option<[Key; 2]>, labels: Key) {
        self.picture.level = Some(RingLevel { path, source, labels });
    }

    pub fn partition(&mut self, order: Key) {
        self.picture.partition = Some(order);
    }

    pub fn members(&mut self, members: impl IntoIterator<Item = Key>) {
        self.picture.members.extend(members);
    }

    pub fn row_clips(&mut self, row: Key, viewport: Rect, top: f32, height: f32, fill: Option<Rect>) -> (ClipId, ClipId) {
        let bounds = viewport.with_y(top.max(viewport.y0), (top + height).min(viewport.y1));
        let id = self.b.moving_clip(bounds);
        let bar = fill.map(|rect| (self.b.moving_clip(bounds), rect.y0, rect.y1));
        self.picture.row_clips.push(RowClip { row, id, viewport, height, bar });
        (id, bar.map_or(id, |(clip, ..)| clip))
    }

    pub fn ranked(&mut self, ranked: Ranked) -> RankedSlots {
        self.record(Declaration::Ranked(ranked));
        let hidden = Transform::IDENTITY.with_opacity(0.0);
        RankedSlots { up: self.b.slot(ranked.up, hidden), down: self.b.slot(ranked.down, hidden) }
    }

    pub fn ordered(&mut self, ranked: Ranked) {
        self.record(Declaration::Ranked(ranked));
    }

    pub fn length(&mut self, key: Key, length: Tween<f32>) {
        self.record(Declaration::Length(Length { key, length }));
    }

    pub fn eased(&mut self, eased: Eased) -> SlotId {
        self.record(Declaration::Eased(eased));
        let rides = self.b.slot_transform(eased.within).unwrap_or(Transform::IDENTITY);
        let at_rest = if eased.shift { eased.placed(rides, eased.to.from) } else { rides };
        let slot = self.b.slot(eased.key, at_rest);
        self.b.set_slot(slot);
        slot
    }

    pub fn ticks(&mut self, ticks: Ticks, scale: f32, shown: f32) -> Vec<SlotId> {
        let placed = ticks.placed(scale, shown);
        let opacity = ticks.opacity * self.dim;
        let slots = ticks
            .labels
            .iter()
            .zip(placed)
            .map(|(l, left)| self.b.slot(l.key, Transform { translate: Point::new(left.unwrap_or(0.0), 0.0), scale: Point::new(1.0, 1.0), opacity: if left.is_some() { opacity } else { 0.0 } }))
            .collect();
        self.record(Declaration::Ticks(ticks));
        slots
    }

    pub fn domain(&mut self, domain: Domain) {
        self.record(Declaration::Domain(domain));
    }

    fn rest(&self, key: AxisKey) -> Option<(f32, f32)> {
        self.picture.domains.iter().find(|d| d.key == key).map(Domain::shown_at_rest)
    }

    pub fn project(&mut self, p: Projection) -> SlotId {
        self.record(Declaration::Projection(p));
        let p = Projection { opacity: p.opacity * self.dim, ..p };
        let domain = p.y.and_then(|(k, _)| self.rest(k));
        let slot = self.b.slot(p.key, p.transform(0.0, domain));
        self.b.set_slot(slot);
        slot
    }

    pub fn ride(&mut self, key: Key, parent: Key, opacity: f32) -> SlotId {
        let slot = self.b.ride(key, parent, Transform::IDENTITY.with_opacity(opacity * self.dim));
        self.b.set_slot(slot);
        slot
    }

    pub fn stack(&mut self, stack: Stack) -> Vec<SlotId> {
        self.record(Declaration::Stack(stack.clone()));
        let stack = Stack { opacity: stack.opacity * self.dim, ..stack };
        let wanted: Vec<f32> = self.rest(stack.axis).map_or_else(|| stack.items.iter().map(|i| i.anchor.from).collect(), |d| stack.wanted(0.0, d));
        let ys = stack.placed(&wanted);
        for ((i, y), w) in stack.items.iter().zip(&ys).zip(&wanted) {
            if let Some(leader) = i.leader {
                self.b.slot(leader.key, leader.transform(*w, *y, stack.opacity));
            }
        }
        stack
            .items
            .iter()
            .zip(ys)
            .map(|(i, y)| self.b.slot(i.key, Transform { translate: Point::new(i.x, y), scale: Point::new(1.0, 1.0), opacity: stack.opacity }))
            .collect()
    }

    pub fn pulse(&mut self, pulse: Pulse) -> SlotId {
        self.record(Declaration::Pulse(pulse));
        let slot = self.b.slot(pulse.key, Transform::IDENTITY.with_opacity(pulse.high * self.dim));
        self.b.set_slot(slot);
        slot
    }

    pub fn still(&mut self) {
        match self.body {
            Some(key) => {
                self.b.select_slot(key);
            }
            None => self.b.set_slot(SlotId::NONE),
        }
    }

    pub fn want_art(&mut self, handle: &Arc<str>, size: ArtSize) {
        self.record(Declaration::Art(DrawnArt { handle: Arc::clone(handle), size, sprite: None, shown: false, wanted: true }));
    }

    pub(crate) fn drew_art(&mut self, handle: &Arc<str>, size: ArtSize, atlas: &dyn ArtAtlas) {
        self.record(Declaration::Art(DrawnArt { handle: Arc::clone(handle), size, sprite: atlas.sprite(handle, size), shown: atlas.shown(handle), wanted: !atlas.settled(handle, size) }));
    }

    pub(crate) fn art_moved(&self, atlas: &dyn ArtAtlas) -> bool {
        !self.picture.wants.art.is_empty() && self.picture.art.iter().any(|art| art.moved(atlas))
    }

    pub(crate) fn shown_art(&self) -> HashSet<&str> {
        self.picture.art.iter().filter(|art| art.shown).map(|art| &*art.handle).collect()
    }

    pub(crate) fn redraw_art(&mut self, atlas: &dyn ArtAtlas) -> Vec<Key> {
        let moved = |replay: &Replay| replay.declared.iter().any(|d| matches!(d, Declaration::Art(art) if art.moved(atlas)));
        let keys: Vec<Key> = self.groups.iter().filter(|(_, replay)| moved(replay)).map(|(&key, _)| key).collect();
        for &key in &keys {
            self.b.redraw(key);
        }
        keys
    }

    pub(crate) fn wake_after(&mut self, ms: u32) {
        self.record(Declaration::Wake(ms));
    }

    pub(crate) fn with_frame_out(&mut self, paint: impl FnOnce(&mut Out<()>)) {
        let mut frame = Out::<()>::new();
        std::mem::swap(&mut self.b, &mut frame.b);
        frame.root = self.root;
        frame.body = self.body;
        frame.dim = self.dim;
        paint(&mut frame);
        std::mem::swap(&mut self.b, &mut frame.b);
        self.root = frame.root;
        self.body = frame.body;
        for (key, target) in frame.picture.targets {
            match target {
                Target::Frame(control) => {
                    self.picture.targets.insert(key, Target::Frame(control));
                }
                Target::Action(action) => {
                    self.picture.targets.insert(key, Target::Action(action));
                }
                Target::Body(()) => {}
            }
        }
        for p in frame.picture.pulses {
            self.pulse(p);
        }
        for art in frame.picture.art {
            self.record(Declaration::Art(art));
        }
        if let Some(ms) = frame.picture.wants.wake_ms {
            self.wake_after(ms);
        }
        self.picture.moving.extend(frame.picture.moving);
        self.picture.slides.extend(frame.picture.slides);
    }

    pub fn finish(self) -> (Build, Picture<T>) {
        (self.b.finish(), self.picture)
    }
}
