use std::sync::Arc;

use crate::builder::{Build, BuiltHit, Held, Keeping};
use crate::key::{KeyMap, KeySet};
use crate::record::{Record, SlotRecord};
use crate::semantics::Node;
use crate::{Key, Point, Rect, Transform};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Fades {
    pub enter: f32,
    pub exit: f32,
}

impl Fades {
    pub const NONE: Fades = Fades { enter: 0.0, exit: 0.0 };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Run {
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WidgetState {
    pub fraction: f32,
    pub opacity: f32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Patch {
    pub pool_len: Option<u32>,
    pub record_runs: Vec<Run>,
    pub records: Vec<Record>,
    pub order_len: Option<u32>,
    pub order_runs: Vec<Run>,
    pub order: Vec<u32>,
    pub slot_len: Option<u32>,
    pub slot_runs: Vec<Run>,
    pub slots: Vec<SlotRecord>,
    pub clips: Option<Vec<Rect>>,
    pub widget: Option<WidgetState>,
}

impl Patch {
    pub fn is_empty(&self) -> bool {
        self.pool_len.is_none()
            && self.record_runs.is_empty()
            && self.order_len.is_none()
            && self.order_runs.is_empty()
            && self.slot_len.is_none()
            && self.slot_runs.is_empty()
            && self.clips.is_none()
            && self.widget.is_none()
    }

    pub fn bytes(&self) -> usize {
        let runs = (self.record_runs.len() + self.order_runs.len() + self.slot_runs.len()) * 8;
        let lens = [self.pool_len, self.order_len, self.slot_len].iter().filter(|l| l.is_some()).count() * 4;
        runs + lens
            + self.records.len() * size_of::<Record>()
            + self.order.len() * 4
            + self.slots.len() * size_of::<SlotRecord>()
            + self.clips.as_ref().map_or(0, |c| 4 + c.len() * 16)
            + self.widget.map_or(0, |_| 8)
    }
}

#[derive(Clone, Debug)]
struct SlotState {
    key: Key,
    base: Transform,
    fade: f32,
    rate: f32,
    exiting: bool,
    seen: u32,
}

#[derive(Clone, Debug)]
struct MarkState {
    pool: Vec<u32>,
    slot: u16,
    clip: u16,
    retain: bool,
    exiting: bool,
    seen: u32,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pool: Vec<Record>,
    free: Vec<u32>,
    marks: KeyMap<MarkState>,
    seq: Vec<Key>,
    order: Vec<u32>,
    sent_order: Vec<u32>,
    slots: Vec<Option<SlotState>>,
    slot_index: KeyMap<u16>,
    slot_free: Vec<u16>,
    clips: Vec<Rect>,
    hits: Vec<BuiltHit>,
    nodes: Vec<(Node, u16)>,
    fraction: f32,
    opacity: f32,
    generation: u32,
    dirty_records: Vec<u32>,
    dirty_slots: Vec<u16>,
    order_dirty: bool,
    clips_dirty: bool,
    widget_dirty: bool,
    sent_pool_len: u32,
    sent_slot_len: u32,
    held: Arc<KeySet>,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    pub fn new() -> Self {
        Self {
            pool: Vec::new(),
            free: Vec::new(),
            marks: KeyMap::default(),
            seq: Vec::new(),
            order: Vec::new(),
            sent_order: Vec::new(),
            slots: vec![None],
            slot_index: KeyMap::default(),
            slot_free: Vec::new(),
            clips: Vec::new(),
            hits: Vec::new(),
            nodes: Vec::new(),
            fraction: 1.0,
            opacity: 1.0,
            generation: 0,
            dirty_records: Vec::new(),
            dirty_slots: vec![0],
            order_dirty: true,
            clips_dirty: true,
            widget_dirty: true,
            sent_pool_len: u32::MAX,
            sent_slot_len: u32::MAX,
            held: Arc::default(),
        }
    }

    pub fn held(&self) -> Held {
        Held(self.held.clone())
    }

    fn forget(held: &mut Arc<KeySet>, key: &Key, st: &MarkState) {
        if st.retain {
            Arc::make_mut(held).remove(key);
        }
    }

    pub fn mark_count(&self) -> usize {
        self.seq.len()
    }

    pub fn record_count(&self) -> usize {
        self.order.len()
    }

    pub fn pool_len(&self) -> usize {
        self.pool.len()
    }

    pub fn reconcile(&mut self, build: Build, fades: Fades) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let map = self.reconcile_slots(&build, fades);

        let mut new_seq = Vec::with_capacity(build.marks.len() + 8);
        let mut fresh_order = std::mem::take(&mut self.order);
        fresh_order.clear();
        for m in &build.marks {
            let slot = map[usize::from(m.slot)];
            if m.keeping == Keeping::Kept {
                let Some(st) = self.marks.get_mut(&m.key) else { continue };
                if st.slot != slot || st.clip != m.clip {
                    for &i in &st.pool {
                        let r = &mut self.pool[i as usize];
                        r.slot = slot;
                        r.clip = m.clip;
                        self.dirty_records.push(i);
                    }
                    st.slot = slot;
                    st.clip = m.clip;
                }
                st.exiting = false;
                st.seen = generation;
                fresh_order.extend_from_slice(&st.pool);
                new_seq.push(m.key);
                continue;
            }
            let retain = m.keeping == Keeping::Retain;
            let st = match self.marks.get_mut(&m.key) {
                Some(st) => st,
                None => self.marks.entry(m.key).or_insert(MarkState { pool: Vec::new(), slot, clip: m.clip, retain: false, exiting: false, seen: 0 }),
            };
            if st.retain != retain {
                st.retain = retain;
                let held = Arc::make_mut(&mut self.held);
                if retain {
                    held.insert(m.key);
                } else {
                    held.remove(&m.key);
                }
            }
            let recs = &build.records[m.start as usize..(m.start + m.len) as usize];
            while st.pool.len() > recs.len() {
                let i = st.pool.pop().expect("pool index");
                self.free.push(i);
            }
            while st.pool.len() < recs.len() {
                let i = match self.free.pop() {
                    Some(i) => i,
                    None => {
                        self.pool.push(Record::default());
                        (self.pool.len() - 1) as u32
                    }
                };
                st.pool.push(i);
            }
            for (&i, r) in st.pool.iter().zip(recs) {
                let mut r = *r;
                r.slot = map[usize::from(r.slot)];
                let cur = &mut self.pool[i as usize];
                if bytemuck::bytes_of(cur) != bytemuck::bytes_of(&r) {
                    *cur = r;
                    self.dirty_records.push(i);
                }
            }
            st.slot = slot;
            st.clip = m.clip;
            st.exiting = false;
            st.seen = generation;
            fresh_order.extend_from_slice(&st.pool);
            new_seq.push(m.key);
        }

        let mut anchors: KeyMap<Vec<Key>> = KeyMap::default();
        let mut head = Vec::new();
        let mut last_present: Option<Key> = None;
        for key in std::mem::take(&mut self.seq) {
            let st = self.marks.get_mut(&key).expect("retained mark");
            if st.seen == generation {
                last_present = Some(key);
                continue;
            }
            let slot_exiting = self.slots[usize::from(st.slot)].as_ref().is_some_and(|s| s.exiting);
            if st.slot != 0 && slot_exiting {
                st.exiting = true;
                match last_present {
                    Some(p) => anchors.entry(p).or_default().push(key),
                    None => head.push(key),
                }
            } else {
                let st = self.marks.remove(&key).expect("retained mark");
                Self::forget(&mut self.held, &key, &st);
                self.free.extend(st.pool);
            }
        }
        if head.is_empty() && anchors.is_empty() {
            self.seq = new_seq;
            self.order = fresh_order;
            if self.release_dead_slots() || self.order != self.sent_order {
                self.rebuild_order();
            }
        } else {
            let mut seq = head;
            seq.reserve(new_seq.len());
            for key in new_seq {
                seq.push(key);
                if let Some(tail) = anchors.remove(&key) {
                    seq.extend(tail);
                }
            }
            self.seq = seq;
            self.order = fresh_order;
            self.release_dead_slots();
            self.rebuild_order();
        }

        if build.clips != self.clips {
            self.clips = build.clips;
            self.clips_dirty = true;
        }
        self.hits = build.hits.into_iter().map(|h| BuiltHit { slot: map[usize::from(h.slot)], ..h }).collect();
        self.nodes = build.nodes.into_iter().map(|(n, s)| (n, map[usize::from(s)])).collect();
    }

    fn reconcile_slots(&mut self, build: &Build, fades: Fades) -> Vec<u16> {
        let generation = self.generation;
        let mut map = Vec::with_capacity(build.slots.len() + 1);
        map.push(0u16);
        for (key, t) in &build.slots {
            let idx = match self.slot_index.get(key) {
                Some(&idx) => {
                    let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
                    if st.base != *t {
                        st.base = *t;
                        self.dirty_slots.push(idx);
                    }
                    if st.exiting {
                        st.exiting = false;
                        if fades.enter > 0.0 {
                            st.rate = 1.0 / fades.enter;
                        } else {
                            st.fade = 1.0;
                            st.rate = 0.0;
                        }
                        self.dirty_slots.push(idx);
                    }
                    st.seen = generation;
                    idx
                }
                None => {
                    let (fade, rate) = if fades.enter > 0.0 { (0.0, 1.0 / fades.enter) } else { (1.0, 0.0) };
                    let st = SlotState { key: *key, base: *t, fade, rate, exiting: false, seen: generation };
                    let idx = match self.slot_free.pop() {
                        Some(i) => {
                            self.slots[usize::from(i)] = Some(st);
                            i
                        }
                        None => {
                            self.slots.push(Some(st));
                            u16::try_from(self.slots.len() - 1).expect("more than 65535 slots in one widget")
                        }
                    };
                    self.slot_index.insert(*key, idx);
                    self.dirty_slots.push(idx);
                    idx
                }
            };
            map.push(idx);
        }
        for (i, s) in self.slots.iter_mut().enumerate().skip(1) {
            let Some(st) = s else { continue };
            if st.seen == generation || st.exiting {
                continue;
            }
            st.exiting = true;
            if fades.exit > 0.0 {
                st.rate = -1.0 / fades.exit;
            } else {
                st.rate = 0.0;
                st.fade = 0.0;
            }
            self.dirty_slots.push(i as u16);
        }
        map
    }

    fn release_dead_slots(&mut self) -> bool {
        let mut released = false;
        for i in 1..self.slots.len() {
            let dead = self.slots[i].as_ref().is_some_and(|s| s.exiting && s.fade <= 0.0);
            if !dead {
                continue;
            }
            let st = self.slots[i].take().expect("dead slot");
            self.slot_index.remove(&st.key);
            self.slot_free.push(i as u16);
            released = true;
        }
        if !released {
            return false;
        }
        let slots = &self.slots;
        let marks = &mut self.marks;
        let free = &mut self.free;
        let held = &mut self.held;
        self.seq.retain(|key| {
            let st = &marks[key];
            let alive = st.slot == 0 || slots[usize::from(st.slot)].is_some();
            if !alive {
                let st = marks.remove(key).expect("retained mark");
                Self::forget(held, key, &st);
                free.extend(st.pool);
            }
            alive
        });
        true
    }

    fn rebuild_order(&mut self) {
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        for key in &self.seq {
            order.extend_from_slice(&self.marks[key].pool);
        }
        if order != self.sent_order {
            self.order_dirty = true;
        }
        self.order = order;
    }

    pub fn advance(&mut self, dt: f32) {
        let mut any_dead = false;
        for (i, s) in self.slots.iter_mut().enumerate().skip(1) {
            let Some(st) = s else { continue };
            if st.rate == 0.0 {
                continue;
            }
            st.fade = (st.fade + st.rate * dt).clamp(0.0, 1.0);
            if st.fade <= 0.0 || st.fade >= 1.0 {
                st.rate = 0.0;
            }
            any_dead |= st.exiting && st.fade <= 0.0;
            self.dirty_slots.push(i as u16);
        }
        if any_dead {
            self.release_dead_slots();
            self.rebuild_order();
        }
    }

    pub fn set_transform(&mut self, key: Key, transform: Transform) -> bool {
        let Some(&idx) = self.slot_index.get(&key) else { return false };
        let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
        if st.base != transform {
            st.base = transform;
            self.dirty_slots.push(idx);
        }
        true
    }

    pub fn transform(&self, key: Key) -> Option<Transform> {
        let idx = *self.slot_index.get(&key)?;
        self.slots[usize::from(idx)].as_ref().map(|s| s.base)
    }

    pub fn set_fraction(&mut self, fraction: f32) {
        if self.fraction != fraction {
            self.fraction = fraction;
            self.widget_dirty = true;
        }
    }

    pub fn set_opacity(&mut self, opacity: f32) {
        if self.opacity != opacity {
            self.opacity = opacity;
            self.widget_dirty = true;
        }
    }

    pub fn is_settled(&self) -> bool {
        self.slots.iter().flatten().all(|s| s.rate == 0.0)
    }

    fn slot_record(&self, i: u16) -> SlotRecord {
        match self.slots.get(usize::from(i)).and_then(Option::as_ref) {
            Some(st) => SlotRecord {
                translate: [st.base.translate.x, st.base.translate.y],
                scale: [st.base.scale.x, st.base.scale.y],
                opacity: st.base.opacity * st.fade,
                pad: [0.0; 3],
            },
            None => SlotRecord::IDENTITY,
        }
    }

    fn slot_transform(&self, i: u16) -> Transform {
        self.slots.get(usize::from(i)).and_then(Option::as_ref).map_or(Transform::IDENTITY, |s| s.base)
    }

    pub fn patch(&mut self) -> Patch {
        let mut p = Patch::default();
        let pool_len = self.pool.len() as u32;
        if pool_len != self.sent_pool_len {
            p.pool_len = Some(pool_len);
            self.sent_pool_len = pool_len;
        }
        let mut dirty = std::mem::take(&mut self.dirty_records);
        dirty.sort_unstable();
        dirty.dedup();
        for_runs(&dirty, |first, count| {
            p.record_runs.push(Run { first, count });
            p.records.extend_from_slice(&self.pool[first as usize..(first + count) as usize]);
        });
        dirty.clear();
        self.dirty_records = dirty;

        if self.order_dirty {
            let n = self.order.len();
            if n as u32 != self.sent_order.len() as u32 {
                p.order_len = Some(n as u32);
            }
            let mut i = 0;
            while i < n {
                if self.sent_order.get(i) == Some(&self.order[i]) {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < n && self.sent_order.get(i) != Some(&self.order[i]) {
                    i += 1;
                }
                p.order_runs.push(Run { first: start as u32, count: (i - start) as u32 });
                p.order.extend_from_slice(&self.order[start..i]);
            }
            self.sent_order.clear();
            self.sent_order.extend_from_slice(&self.order);
            self.order_dirty = false;
        }

        let slot_len = self.slots.len() as u32;
        if slot_len != self.sent_slot_len {
            p.slot_len = Some(slot_len);
            self.sent_slot_len = slot_len;
        }
        let mut ds: Vec<u32> = self.dirty_slots.drain(..).map(u32::from).collect();
        ds.sort_unstable();
        ds.dedup();
        for_runs(&ds, |first, count| {
            p.slot_runs.push(Run { first, count });
            for i in first..first + count {
                p.slots.push(self.slot_record(i as u16));
            }
        });

        if self.clips_dirty {
            p.clips = Some(self.clips.clone());
            self.clips_dirty = false;
        }
        if self.widget_dirty {
            p.widget = Some(WidgetState { fraction: self.fraction, opacity: self.opacity });
            self.widget_dirty = false;
        }
        p
    }

    pub fn hit(&self, point: Point) -> Option<Key> {
        self.hits.iter().rev().find(|h| transform_rect(&self.slot_transform(h.slot), h.rect).contains(point)).map(|h| h.key)
    }

    pub fn semantics(&self) -> Vec<Node> {
        self.nodes
            .iter()
            .map(|(n, s)| Node { bounds: transform_rect(&self.slot_transform(*s), n.bounds), ..n.clone() })
            .collect()
    }

    pub fn draw_list(&self) -> Vec<(Record, SlotRecord)> {
        self.order.iter().map(|&i| {
            let r = self.pool[i as usize];
            (r, self.slot_record(r.slot))
        }).collect()
    }
}

fn for_runs(sorted: &[u32], mut f: impl FnMut(u32, u32)) {
    let mut i = 0;
    while i < sorted.len() {
        let first = sorted[i];
        let mut count = 1;
        while i + (count as usize) < sorted.len() && sorted[i + count as usize] == first + count {
            count += 1;
        }
        f(first, count);
        i += count as usize;
    }
}

pub(crate) fn transform_rect(t: &Transform, r: Rect) -> Rect {
    let a = t.apply(Point::new(r.x0, r.y0));
    let b = t.apply(Point::new(r.x1, r.y1));
    Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presented {
    pub pool: Vec<Record>,
    pub order: Vec<u32>,
    pub slots: Vec<SlotRecord>,
    pub clips: Vec<Rect>,
    pub fraction: f32,
    pub opacity: f32,
}

impl Presented {
    pub fn apply(&mut self, p: &Patch) {
        if let Some(n) = p.pool_len {
            self.pool.resize(n as usize, Record::default());
        }
        let mut k = 0;
        for run in &p.record_runs {
            let (a, n) = (run.first as usize, run.count as usize);
            self.pool[a..a + n].copy_from_slice(&p.records[k..k + n]);
            k += n;
        }
        if let Some(n) = p.order_len {
            self.order.resize(n as usize, 0);
        }
        let mut k = 0;
        for run in &p.order_runs {
            let (a, n) = (run.first as usize, run.count as usize);
            self.order[a..a + n].copy_from_slice(&p.order[k..k + n]);
            k += n;
        }
        if let Some(n) = p.slot_len {
            self.slots.resize(n as usize, SlotRecord::IDENTITY);
        }
        let mut k = 0;
        for run in &p.slot_runs {
            let (a, n) = (run.first as usize, run.count as usize);
            self.slots[a..a + n].copy_from_slice(&p.slots[k..k + n]);
            k += n;
        }
        if let Some(c) = &p.clips {
            self.clips.clone_from(c);
        }
        if let Some(w) = p.widget {
            self.fraction = w.fraction;
            self.opacity = w.opacity;
        }
    }

    pub fn draw_list(&self) -> Vec<(Record, SlotRecord)> {
        self.order
            .iter()
            .map(|&i| {
                let r = self.pool[i as usize];
                (r, self.slots.get(usize::from(r.slot)).copied().unwrap_or(SlotRecord::IDENTITY))
            })
            .collect()
    }
}
