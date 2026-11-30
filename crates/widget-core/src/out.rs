use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Build, Key, KeyMap, Node, NodeId, Point, Rect, SceneBuilder, SlotId, Stamp, Transform, Tween};

use crate::body::Action;
use crate::frame::FrameControl;
use crate::project::{Domain, Projection, Stack};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target<T> {
    Frame(FrameControl),
    Action(Action),
    Body(T),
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
    pub fn scale_at(&self, shown: f32) -> f32 {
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
pub struct Pulse {
    pub key: Key,
    pub low: f32,
    pub high: f32,
    pub period: f32,
    pub only_playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowWindow {
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wants {
    pub art: Vec<Arc<str>>,
    pub rows: Option<RowWindow>,
    pub wake_ms: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Picture<T> {
    pub targets: HashMap<Key, Target<T>>,
    pub moving: Vec<Moving>,
    pub axes: Vec<Axis>,
    pub pulses: Vec<Pulse>,
    pub domains: Vec<Domain>,
    pub projections: Vec<Projection>,
    pub stacks: Vec<Stack>,
    pub wants: Wants,
}

impl<T> Default for Picture<T> {
    fn default() -> Self {
        Self {
            targets: HashMap::new(),
            moving: Vec::new(),
            axes: Vec::new(),
            pulses: Vec::new(),
            domains: Vec::new(),
            projections: Vec::new(),
            stacks: Vec::new(),
            wants: Wants::default(),
        }
    }
}

impl<T: Clone> Picture<T> {
    pub fn target(&self, key: Key) -> Option<Target<T>> {
        self.targets.get(&key).cloned()
    }
}

#[derive(Clone, Debug, Default)]
struct Replay {
    moving: Vec<Moving>,
    pulses: Vec<Pulse>,
    art: Vec<Arc<str>>,
    wake_ms: Option<u32>,
    domains: Vec<Domain>,
    projections: Vec<Projection>,
    stacks: Vec<Stack>,
    seen: u32,
}

pub struct Out<T> {
    pub b: SceneBuilder,
    picture: Picture<T>,
    root: Option<Key>,
    body: Option<SlotId>,
    dim: f32,
    groups: KeyMap<Replay>,
    capture: Option<Replay>,
    step: u32,
    touched: usize,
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
            step: 0,
            touched: 0,
        }
    }

    pub fn begin(&mut self) {
        self.b.clear();
        let p = &mut self.picture;
        p.moving.clear();
        p.axes.clear();
        p.pulses.clear();
        p.domains.clear();
        p.projections.clear();
        p.stacks.clear();
        p.wants.art.clear();
        p.wants.rows = None;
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
    }

    pub fn group(&mut self, key: Key, stamp: Stamp, draw: impl FnOnce(&mut Self)) {
        self.touched += 1;
        if self.b.group(key, stamp) {
            let mut replay = self.groups.remove(&key).expect("a kept group was drawn through Out::group last step");
            let dim = self.dim;
            let p = &mut self.picture;
            p.moving.extend(replay.moving.iter().map(|m| Moving { opacity: m.opacity * dim, ..*m }));
            p.pulses.extend_from_slice(&replay.pulses);
            for d in &replay.domains {
                p.domains.retain(|x| x.key != d.key);
                p.domains.push(*d);
            }
            p.projections.extend(replay.projections.iter().map(|x| Projection { opacity: x.opacity * dim, ..*x }));
            p.stacks.extend(replay.stacks.iter().map(|x| Stack { opacity: x.opacity * dim, ..x.clone() }));
            for a in &replay.art {
                self.want(a);
            }
            if let Some(ms) = replay.wake_ms {
                self.wake(ms);
            }
            replay.seen = self.step;
            self.groups.insert(key, replay);
            return;
        }
        let mut replay = self.groups.remove(&key).unwrap_or_default();
        replay.moving.clear();
        replay.pulses.clear();
        replay.art.clear();
        replay.wake_ms = None;
        replay.domains.clear();
        replay.projections.clear();
        replay.stacks.clear();
        self.capture = Some(replay);
        draw(self);
        self.b.end_group();
        let mut replay = self.capture.take().expect("group capture");
        replay.seen = self.step;
        self.groups.insert(key, replay);
    }

    pub fn picture(&self) -> &Picture<T> {
        &self.picture
    }

    pub fn retain_targets(&mut self, live: impl Fn(&Key) -> bool) {
        self.picture.targets.retain(|k, _| live(k));
    }

    pub fn target_count(&self) -> usize {
        self.picture.targets.len()
    }

    pub fn root(&self) -> Option<Key> {
        self.root
    }

    pub(crate) fn set_root(&mut self, root: Key) {
        self.root = Some(root);
    }

    pub fn node(&mut self, node: Node) -> NodeId {
        match (node.parent, self.root) {
            (None, Some(root)) => self.b.node_in(node, root),
            _ => self.b.node(node),
        }
    }

    fn hit_any(&mut self, target: Target<T>, rect: Rect) -> Key {
        let key = Key::of(("hit", &target));
        self.b.hit(key, rect);
        self.picture.targets.insert(key, target);
        key
    }

    pub fn hit(&mut self, target: T, rect: Rect) -> Key {
        self.hit_any(Target::Body(target), rect)
    }

    pub(crate) fn hit_frame(&mut self, control: FrameControl, rect: Rect) -> Key {
        self.hit_any(Target::Frame(control), rect)
    }

    pub(crate) fn hit_action(&mut self, action: Action, rect: Rect) -> Key {
        self.hit_any(Target::Action(action), rect)
    }

    pub fn axis(&mut self, axis: Axis) {
        self.picture.axes.retain(|a| a.key != axis.key);
        self.picture.axes.push(axis);
    }

    pub(crate) fn begin_body(&mut self, dim: f32) {
        self.dim = dim;
        let key = Key::of("body");
        let slot = self.moving(Moving { key, x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
        self.body = Some(slot);
    }

    pub fn moving(&mut self, moving: Moving) -> SlotId {
        if let Some(c) = &mut self.capture {
            c.moving.push(moving);
        }
        let slot = self.declare(moving);
        self.b.set_slot(slot);
        slot
    }

    fn declare(&mut self, moving: Moving) -> SlotId {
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
        self.picture.moving.push(moving);
        self.b.slot(moving.key, transform)
    }

    pub fn domain(&mut self, domain: Domain) {
        if let Some(c) = &mut self.capture {
            c.domains.push(domain);
        }
        self.picture.domains.retain(|d| d.key != domain.key);
        self.picture.domains.push(domain);
    }

    fn rest(&self, key: AxisKey) -> Option<(f32, f32)> {
        self.picture.domains.iter().find(|d| d.key == key).map(Domain::shown_at_rest)
    }

    pub fn project(&mut self, p: Projection) -> SlotId {
        if let Some(c) = &mut self.capture {
            c.projections.push(p);
        }
        let p = Projection { opacity: p.opacity * self.dim, ..p };
        let domain = p.y.and_then(|(k, _)| self.rest(k));
        let slot = self.b.slot(p.key, p.transform(0.0, domain));
        self.picture.projections.push(p);
        self.b.set_slot(slot);
        slot
    }

    pub fn stack(&mut self, stack: Stack) -> Vec<SlotId> {
        if let Some(c) = &mut self.capture {
            c.stacks.push(stack.clone());
        }
        let stack = Stack { opacity: stack.opacity * self.dim, ..stack };
        let ys = self.rest(stack.axis).map_or_else(|| stack.items.iter().map(|i| i.anchor.from).collect(), |d| stack.place(0.0, d));
        let slots = stack
            .items
            .iter()
            .zip(ys)
            .map(|(i, y)| self.b.slot(i.key, Transform { translate: Point::new(i.x, y), scale: Point::new(1.0, 1.0), opacity: stack.opacity }))
            .collect();
        self.picture.stacks.push(stack);
        slots
    }

    pub fn pulse(&mut self, pulse: Pulse) -> SlotId {
        if let Some(c) = &mut self.capture {
            c.pulses.push(pulse);
        }
        let slot = self.b.slot(pulse.key, Transform::IDENTITY.with_opacity(pulse.high));
        self.picture.pulses.push(pulse);
        self.b.set_slot(slot);
        slot
    }

    pub fn still(&mut self) {
        self.b.set_slot(self.body.unwrap_or(SlotId::NONE));
    }

    pub fn want_art(&mut self, handle: &Arc<str>) {
        if let Some(c) = &mut self.capture {
            c.art.push(handle.clone());
        }
        self.want(handle);
    }

    fn want(&mut self, handle: &Arc<str>) {
        if !self.picture.wants.art.contains(handle) {
            self.picture.wants.art.push(handle.clone());
        }
    }

    pub fn want_rows(&mut self, window: RowWindow) {
        self.picture.wants.rows = Some(window);
    }

    pub fn wake_after(&mut self, ms: u32) {
        if let Some(c) = &mut self.capture {
            c.wake_ms = Some(c.wake_ms.map_or(ms, |m| m.min(ms)));
        }
        self.wake(ms);
    }

    fn wake(&mut self, ms: u32) {
        let w = &mut self.picture.wants.wake_ms;
        *w = Some(w.map_or(ms, |m| m.min(ms)));
    }

    pub fn finish(self) -> (Build, Picture<T>) {
        (self.b.finish(), self.picture)
    }
}
