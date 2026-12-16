use crate::fault::{Fault, FaultKind, Faults};
use crate::builder::{CLIP_LIMIT, clip_bits, Build, BuiltHit, BuiltNode, ItemRanges, MarkKind, Owner, SLOT_LIMIT, SceneBuilder, Stamp, ranges};
use crate::key::KeyMap;
use crate::record::{Record, SlotRecord};
use crate::semantics::{Node, NodeId};
use crate::{BandEdges, Key, Nudge, Point, Rect, Transform, Tween, Wave};

mod numbers;

fn fresh_epoch() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) const BLANK: u32 = 0;
const UNPLACED: u32 = u32::MAX;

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

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ReconcileStats {
    pub marks_built: usize,
    pub records_built: usize,
    pub groups: usize,
    pub groups_kept: usize,
    pub restructured: bool,
}

#[derive(Clone, Debug)]
struct SlotState {
    key: Key,
    base: Transform,
    nudge: Nudge,
    wave: Option<Wave>,
    fade: f32,
    rate: f32,
    exiting: bool,
    queued: bool,
    seen: u64,
    parent: u16,
}

#[derive(Clone, Debug)]
struct MarkState {
    pool: Vec<u32>,
    group: Option<Key>,
    slot: u16,
    kind: MarkKind,
    exiting: bool,
    seen: u64,
    at: u32,
    cap: u32,
    shown: u32,
    floor: u32,
    shrunk: bool,
    owner: Option<Owner>,
    laid: Option<Rect>,
}

impl MarkState {
    fn len(&self) -> u32 {
        self.pool.len() as u32
    }

    fn fits(&self) -> bool {
        self.at != UNPLACED && self.len() <= self.cap
    }

    fn need(&self) -> u32 {
        let len = self.len().max(self.floor);
        len + if self.kind == MarkKind::Shape { 0 } else { len / 4 + 2 }
    }

    fn preferred(&self) -> u32 {
        if self.fits() { self.cap } else { self.need() }
    }
}

#[derive(Clone, Debug, Default)]
struct ItemState {
    group: Option<(Key, Stamp)>,
    marks: Vec<Key>,
    hits: Vec<BuiltHit>,
    nodes: Vec<BuiltNode>,
}

#[derive(Clone, Copy, Debug)]
struct Fading {
    above: u32,
    group: Option<Key>,
    clip: Option<Rect>,
    hit: BuiltHit,
}

#[derive(Clone, Copy, Debug)]
struct Region {
    target: Key,
    reach: crate::Reach,
    laid: Option<Rect>,
    start: u32,
    len: u32,
}

const TARGET_CELL_PX: f32 = 16.0;
const MAX_GRID_CELLS: usize = 4096;
const MAX_REGION_CELLS: usize = 256;

#[derive(Clone, Debug, Default)]
struct ExtentCache {
    epoch: u64,
    values: KeyMap<Option<Rect>>,
}

#[derive(Clone, Debug)]
struct Grid {
    bounds: Rect,
    inv_cell: f32,
    cols: u32,
    rows: u32,
    offsets: Vec<u32>,
    entries: Vec<u32>,
    overflow: Vec<u32>,
    swept: bool,
    fraction_bits: u32,
}

#[derive(Clone, Debug, Default)]
struct Owned {
    regions: Vec<Region>,
    pool: Vec<u32>,
    target_head: KeyMap<u32>,
    target_next: Vec<u32>,
    slot_used: Vec<bool>,
    grid: std::cell::RefCell<Option<Grid>>,
    extents: std::cell::RefCell<ExtentCache>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Painted {
    pub key: Key,
    pub at: u32,
    pub inks: [u32; 2],
}

pub fn repainted(live: &[Painted], probe: &[Painted]) -> Vec<Key> {
    let held: std::collections::HashMap<(Key, u32), [u32; 2]> = live.iter().map(|p| ((p.key, p.at), p.inks)).collect();
    let mut keys: Vec<Key> = probe.iter().filter(|p| held.get(&(p.key, p.at)).is_some_and(|inks| *inks != p.inks)).map(|p| p.key).collect();
    keys.sort_unstable_by_key(|key| key.0);
    keys.dedup();
    keys
}

#[derive(Clone, Debug)]
pub struct Scene {
    pool: Vec<Record>,
    free: Vec<u32>,
    marks: KeyMap<MarkState>,
    seq: Vec<Key>,
    order: Vec<u32>,
    items: Vec<ItemState>,
    fading: Vec<Fading>,
    present: usize,
    need: usize,
    slots: Vec<Option<SlotState>>,
    moving: Vec<u16>,
    numbers: numbers::Numbers,
    active_slots: usize,
    slot_index: KeyMap<u16>,
    slot_free: Vec<u16>,
    riding: Vec<u16>,
    slot_map: Vec<u16>,
    clips: Vec<Rect>,
    live_clips: usize,
    fraction: f32,
    opacity: f32,
    generation: u64,
    received: u64,
    pick_epoch: u64,
    semantics_epoch: u64,
    stats: ReconcileStats,
    faults: Vec<Fault>,
    clock: Option<i32>,
    resolved: std::cell::OnceCell<Resolved>,
    owned: std::cell::OnceCell<Owned>,
    dirty_records: Vec<u32>,
    dirty_order: Vec<u32>,
    dirty_slots: Vec<u32>,
    clips_dirty: bool,
    widget_dirty: bool,
    sent_pool_len: u32,
    sent_order_len: u32,
    sent_slot_len: u32,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

fn put(order: &mut Vec<u32>, dirty: &mut Vec<u32>, at: u32, value: u32) {
    #[cfg(test)]
    crate::work::add(&crate::work::ORDER_PUTS, 1);
    let i = at as usize;
    if i == order.len() {
        order.push(value);
        dirty.push(at);
    } else if order[i] != value {
        order[i] = value;
        dirty.push(at);
    }
}

fn same_transform(a: &Transform, b: &Transform) -> bool {
    let bits = |t: &Transform| [t.translate.x, t.translate.y, t.scale.x, t.scale.y, t.opacity].map(f32::to_bits);
    bits(a) == bits(b)
}

fn queue(moving: &mut Vec<u16>, st: &mut SlotState, idx: u16) {
    if !st.queued {
        st.queued = true;
        moving.push(idx);
    }
}

fn increasing(starts: &[u32]) -> Vec<bool> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; starts.len()];
    for (i, &v) in starts.iter().enumerate() {
        if v == UNPLACED {
            continue;
        }
        let at = tails.partition_point(|&t| starts[t] < v);
        if at > 0 {
            prev[i] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut keep = vec![false; starts.len()];
    let mut at = tails.last().copied();
    while let Some(i) = at {
        keep[i] = true;
        at = (prev[i] != usize::MAX).then_some(prev[i]);
    }
    keep
}

impl Scene {
    pub fn new() -> Self {
        Self {
            pool: vec![Record::default()],
            free: Vec::new(),
            marks: KeyMap::default(),
            seq: Vec::new(),
            order: Vec::new(),
            items: Vec::new(),
            fading: Vec::new(),
            present: 0,
            need: 0,
            slots: vec![None],
            moving: Vec::new(),
            numbers: numbers::Numbers::default(),
            active_slots: 0,
            slot_index: KeyMap::default(),
            slot_free: Vec::new(),
            riding: Vec::new(),
            slot_map: Vec::new(),
            clips: Vec::new(),
            live_clips: 0,
            fraction: 1.0,
            opacity: 1.0,
            generation: 0,
            received: fresh_epoch(),
            pick_epoch: fresh_epoch(),
            semantics_epoch: fresh_epoch(),
            stats: ReconcileStats::default(),
            faults: Vec::new(),
            clock: None,
            resolved: std::cell::OnceCell::new(),
            owned: std::cell::OnceCell::new(),
            dirty_records: vec![BLANK],
            dirty_order: Vec::new(),
            dirty_slots: vec![0],
            clips_dirty: true,
            widget_dirty: true,
            sent_pool_len: u32::MAX,
            sent_order_len: u32::MAX,
            sent_slot_len: u32::MAX,
        }
    }

    pub fn mark_count(&self) -> usize {
        self.seq.len()
    }

    pub fn record_count(&self) -> usize {
        self.order.iter().filter(|&&i| i != BLANK).count()
    }

    pub fn pool_len(&self) -> usize {
        self.pool.len()
    }

    pub fn order_len(&self) -> usize {
        self.order.len()
    }

    pub fn last_reconcile(&self) -> ReconcileStats {
        self.stats
    }

    pub fn faults(&self) -> Faults {
        Faults(self.resolved().faults.clone())
    }

    pub fn preserve_faults(&mut self, faults: Faults) {
        if faults.is_empty() {
            return;
        }
        self.faults.extend(faults.0);
        self.resolved = std::cell::OnceCell::new();
    }

    fn resolved(&self) -> &Resolved {
        self.resolved.get_or_init(|| {
            let nodes: Vec<&BuiltNode> = self.items.iter().flat_map(|it| &it.nodes).collect();
            let mut index: KeyMap<u32> = KeyMap::default();
            for (i, n) in nodes.iter().enumerate() {
                index.entry(n.node.key).or_insert(i as u32);
            }
            let mut parents: Vec<Option<u32>> = nodes.iter().map(|n| n.parent.and_then(|k| index.get(&k).copied())).collect();
            let mut faults = self.faults.clone();
            faults.extend(cut_cycles(&mut parents).into_iter().map(|i| Fault { kind: FaultKind::ParentCycle, key: nodes[i].node.key, dropped: None }));
            let hours = inherited_hours(&nodes, &parents);
            Resolved { parents, hours, faults }
        })
    }

    pub fn reconcile(&mut self, build: Build, fades: Fades) {
        let mut build = build;
        self.apply(&mut build, fades);
    }

    pub fn reconcile_from(&mut self, builder: &mut SceneBuilder, fades: Fades) {
        self.apply(builder.build_mut(), fades);
        builder.commit(self.received);
    }

    pub(crate) fn received(&self) -> u64 {
        self.received
    }

    fn apply(&mut self, build: &mut Build, fades: Fades) {
        assert!(build.kept == 0 || build.bound == Some(self.received), "a build keeps groups only for the scene its builder was bound to");
        self.received = fresh_epoch();
        self.generation += 1;
        self.pick_epoch = fresh_epoch();
        self.semantics_epoch = fresh_epoch();
        self.owned = std::cell::OnceCell::new();
        let generation = self.generation;
        let revived = self.reconcile_slots(build, fades);
        self.ride_slots(build);
        self.stats = ReconcileStats {
            marks_built: build.marks.len(),
            records_built: build.records.len(),
            groups: build.groups as usize,
            groups_kept: build.kept_groups(),
            restructured: false,
        };

        let mut in_place = true;
        let ends = build.ends();
        self.faults.clone_from(&build.faults);
        let step = match (self.clock, build.clock) {
            (Some(old), Some(new)) if new > old => numbers::ClockStep::Advancing,
            (Some(old), Some(new)) if new == old => numbers::ClockStep::Same,
            _ => numbers::ClockStep::Reset,
        };
        self.clock = build.clock;
        self.resolved = std::cell::OnceCell::new();
        let Build { marks: built, records, items: built_items, fresh, .. } = &*build;
        for &ii in fresh {
            let ii = ii as usize;
            let group = built_items[ii].group.map(|g| g.0);
            for m in &built[ranges(built_items, ends, ii).marks] {
            let slot = self.slot_map[usize::from(m.slot)];
            let recs = &records[m.start as usize..(m.start + m.len) as usize];
            let st = self.marks.entry(m.key).or_insert_with(|| MarkState { pool: Vec::new(), group, slot, kind: m.kind, exiting: false, seen: 0, at: UNPLACED, cap: 0, shown: 0, floor: 0, shrunk: false, owner: None, laid: None });
            let outgoing = self.numbers.update(m, st, &self.pool, recs, step);
            let len = recs.len() + outgoing.len();
            let kept_len = st.pool.len().min(len) as u32;
            let placed = st.at != UNPLACED;
            let before = if placed { st.need() as usize } else { 0 };
            while st.pool.len() > len {
                let i = st.pool.pop().expect("pool index");
                self.free.push(i);
            }
            while st.pool.len() < len {
                let i = match self.free.pop() {
                    Some(i) => i,
                    None => {
                        self.pool.push(Record::default());
                        (self.pool.len() - 1) as u32
                    }
                };
                st.pool.push(i);
            }
            for (&i, r) in st.pool.iter().zip(recs.iter().chain(outgoing)) {
                let mut r = *r;
                r.slot = self.slot_map[usize::from(r.slot)];
                let cur = &mut self.pool[i as usize];
                if bytemuck::bytes_of(cur) != bytemuck::bytes_of(&r) {
                    *cur = r;
                    self.dirty_records.push(i);
                }
            }
            self.numbers.tint(m.key, &st.pool, &mut self.pool, &mut self.dirty_records);
            st.group = group;
            st.slot = slot;
            st.kind = m.kind;
            st.owner = m.owner;
            st.laid = m.laid;
            st.exiting = false;
            st.seen = generation;
            if st.shrunk && st.len() > st.cap {
                st.floor = st.len();
                st.shrunk = false;
            }
            if placed {
                self.need = self.need + st.need() as usize - before;
            }
            if st.fits() {
                for j in kept_len.min(st.shown)..st.len() {
                    put(&mut self.order, &mut self.dirty_order, st.at + j, st.pool[j as usize]);
                }
                for j in st.len()..st.shown {
                    put(&mut self.order, &mut self.dirty_order, st.at + j, BLANK);
                }
                st.shown = st.len();
            } else {
                in_place = false;
            }
            }
        }

        let same = in_place && !revived && build.dropped.is_empty() && self.same_items(build);
        if same {
            let ends = build.ends();
            let Build { hits, nodes, items, fresh, .. } = build;
            let mut nodes = nodes.drain(..);
            for &i in fresh.iter() {
                let i = i as usize;
                let it = &items[i];
                let r = ranges(items, ends, i);
                let item = &mut self.items[i];
                item.group = it.group;
                fill(item, hits, &mut nodes, &r, &self.slot_map);
            }
        } else {
            self.stats.restructured = true;
            self.restructure(build, generation);
        }

        self.compact_if_bloated();
        self.live_clips = build.clips.len();
        let fading = self.seq.len() != self.present;
        let clips_hold = same && fading && self.clips.starts_with(&build.clips);
        if !clips_hold && (build.clips != self.clips || fading) {
            let mut clips = build.clips.clone();
            if fading {
                let mut index: Option<crate::builder::ClipMap> = None;
                let mut moved = vec![0u16; self.clips.len() + 1];
                let mut added = Vec::new();
                let mut retire: KeyMap<()> = KeyMap::default();
                for key in &self.seq {
                    let st = &self.marks[key];
                    if !st.exiting {
                        continue;
                    }
                    let base = clips.len();
                    added.clear();
                    let mut fits = true;
                    for &i in &st.pool {
                        let old = usize::from(self.pool[i as usize].clip);
                        if old == 0 || moved[old] != 0 {
                            continue;
                        }
                        #[cfg(test)]
                        crate::work::add(&crate::work::CLIP_REMAP, 1);
                        let rect = self.clips[old - 1];
                        let map = index.get_or_insert_with(|| clips.iter().enumerate().map(|(at, c)| (clip_bits(*c), (at + 1) as u16)).collect());
                        moved[old] = match map.get(&clip_bits(rect)) {
                            Some(&id) => id,
                            None if clips.len() < CLIP_LIMIT => {
                                clips.push(rect);
                                let id = clips.len() as u16;
                                map.insert(clip_bits(rect), id);
                                added.push(old);
                                id
                            }
                            None => {
                                fits = false;
                                break;
                            }
                        };
                    }
                    if !fits {
                        let map = index.as_mut().expect("a clip was looked up");
                        for rect in clips.drain(base..) {
                            map.remove(&clip_bits(rect));
                        }
                        for &old in &added {
                            moved[old] = 0;
                        }
                        retire.insert(*key, ());
                        continue;
                    }
                    for &i in &st.pool {
                        let r = &mut self.pool[i as usize];
                        let to = moved[usize::from(r.clip)];
                        if r.clip != 0 && r.clip != to {
                            r.clip = to;
                            self.dirty_records.push(i);
                        }
                    }
                }
                if !retire.is_empty() {
                    self.retire(&retire);
                }
            }
            if clips != self.clips {
                self.clips = clips;
                self.clips_dirty = true;
            }
        }
    }

    fn clip_rect(&self, clip: u16) -> Option<Rect> {
        clip.checked_sub(1).and_then(|i| self.clips.get(usize::from(i))).copied()
    }

    fn same_items(&self, build: &Build) -> bool {
        #[cfg(test)]
        crate::work::add(&crate::work::ITEM_VISITS, build.items.len());
        let ends = build.ends();
        build.items.len() == self.items.len()
            && build.items.iter().zip(&self.items).enumerate().all(|(i, (it, old))| {
                if it.group.map(|g| g.0) != old.group.map(|g| g.0) {
                    return false;
                }
                if it.kept {
                    assert!(it.group == old.group, "a kept group must be the one this scene received last");
                    return true;
                }
                let r = ranges(&build.items, ends, i).marks;
                r.len() == old.marks.len() && build.marks[r].iter().zip(&old.marks).all(|(m, k)| m.key == *k)
            })
    }

    fn leaving(&mut self, build: &Build, generation: u64) -> Vec<(Option<Key>, Fading)> {
        let exiting = |slots: &[Option<SlotState>], slot: u16| slots[usize::from(slot)].as_ref().is_some_and(|s| s.exiting);
        let old = std::mem::take(&mut self.fading);
        if old.is_empty() && !self.slots.iter().flatten().any(|s| s.exiting) {
            return Vec::new();
        }
        let doomed = |group: Option<Key>| group.is_some_and(|g| build.dropped.contains(&g));
        let kept: KeyMap<()> = build.items.iter().filter(|it| it.kept).filter_map(|it| it.group.map(|(k, _)| (k, ()))).collect();
        let mut anchor = None;
        let mut out = Vec::new();
        let mut old = old.into_iter().peekable();
        for (i, it) in self.items.iter().enumerate() {
            while let Some(f) = old.next_if(|f| f.above as usize <= i) {
                if exiting(&self.slots, f.hit.slot) && !doomed(f.group) {
                    out.push((anchor, f));
                }
            }
            let group = it.group.map(|(k, _)| k);
            let still = group.is_some_and(|g| kept.contains_key(&g));
            for m in &it.marks {
                if still || self.marks.get(m).is_some_and(|st| st.seen == generation) {
                    anchor = Some(*m);
                }
            }
            if still || doomed(group) {
                continue;
            }
            for h in it.hits.iter().filter(|h| exiting(&self.slots, h.slot)) {
                out.push((anchor, Fading { above: 0, group, clip: self.clip_rect(h.clip), hit: *h }));
            }
        }
        out.extend(old.filter(|f| exiting(&self.slots, f.hit.slot) && !doomed(f.group)).map(|f| (anchor, f)));
        out
    }

    fn settle_leaving(&mut self, leaving: Vec<(Option<Key>, Fading)>) {
        if leaving.is_empty() {
            return;
        }
        let mut above: KeyMap<u32> = KeyMap::default();
        for (i, it) in self.items.iter().enumerate() {
            for m in &it.marks {
                above.insert(*m, i as u32 + 1);
            }
        }
        self.fading = leaving.into_iter().map(|(anchor, f)| Fading { above: anchor.and_then(|k| above.get(&k).copied()).unwrap_or(0), ..f }).collect();
        self.fading.sort_by_key(|f| f.above);
    }

    fn restructure(&mut self, build: &mut Build, generation: u64) {
        let leaving = self.leaving(build, generation);
        let mut old_items: KeyMap<ItemState> =
            std::mem::take(&mut self.items).into_iter().filter_map(|it| it.group.map(|(k, _)| (k, it))).collect();
        let ends = build.ends();
        let mut doomed: KeyMap<()> = KeyMap::default();
        for key in &build.dropped {
            old_items.remove(key);
            doomed.insert(*key, ());
        }
        let Build { marks: built, hits, nodes, items: built_items, .. } = build;
        let mut items = Vec::with_capacity(built_items.len());
        let mut present = Vec::with_capacity(self.seq.len() + built.len());
        let mut nodes = nodes.drain(..);
        for (i, it) in built_items.iter().enumerate() {
            let r = ranges(built_items, ends, i);
            if it.kept {
                let (key, _) = it.group.expect("a kept item is a group");
                let old = old_items.remove(&key).filter(|o| o.group == it.group).expect("a kept group must be the one this scene received last");
                for k in &old.marks {
                    let st = self.marks.get_mut(k).expect("kept mark");
                    st.seen = generation;
                    st.exiting = false;
                }
                present.extend_from_slice(&old.marks);
                items.push(old);
            } else {
                let mut item = it.group.and_then(|(k, _)| old_items.remove(&k)).unwrap_or_default();
                item.group = it.group;
                item.marks.clear();
                item.marks.extend(built[r.marks.clone()].iter().map(|m| m.key));
                present.extend_from_slice(&item.marks);
                fill(&mut item, hits, &mut nodes, &r, &self.slot_map);
                items.push(item);
            }
        }
        drop(nodes);
        self.items = items;
        self.settle_leaving(leaving);
        self.present = present.len();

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
            if st.slot != 0 && slot_exiting && !st.group.is_some_and(|g| doomed.contains_key(&g)) {
                st.exiting = true;
                match last_present {
                    Some(p) => anchors.entry(p).or_default().push(key),
                    None => head.push(key),
                }
            } else {
                let st = self.marks.remove(&key).expect("retained mark");
                self.give_back(key, st);
            }
        }
        if head.is_empty() && anchors.is_empty() {
            self.seq = present;
        } else {
            let mut seq = head;
            seq.reserve(present.len());
            for key in present {
                seq.push(key);
                if let Some(tail) = anchors.remove(&key) {
                    seq.extend(tail);
                }
            }
            self.seq = seq;
        }
        self.place();
    }

    fn place(&mut self) {
        #[cfg(test)]
        crate::work::add(&crate::work::PLACES, 1);
        let n = self.seq.len();
        let starts: Vec<u32> = self.seq.iter().map(|k| {
            let st = &self.marks[k];
            if st.fits() { st.at } else { UNPLACED }
        }).collect();
        let mut keep = increasing(&starts);
        let mut cursor = 0u32;
        let mut lens = Vec::with_capacity(n);
        let mut preferred = Vec::with_capacity(n);
        let mut need = 0u32;
        for (i, k) in self.seq.iter().enumerate() {
            let st = &self.marks[k];
            let len = st.len();
            lens.push(len);
            preferred.push(st.preferred());
            need += st.need();
            if keep[i] && st.at >= cursor {
                cursor = st.at + st.cap;
            } else {
                keep[i] = false;
                cursor += len;
            }
        }
        let total: u32 = preferred.iter().sum();
        let inserted: u32 = starts.iter().zip(&preferred).filter(|(s, _)| **s == UNPLACED).map(|(_, p)| *p).sum();
        let limit = total.max(self.order.len() as u32 + inserted);
        let mut tail = total;
        let mut last = None;
        for (i, k) in self.seq.iter().enumerate() {
            tail -= preferred[i];
            if keep[i] {
                let st = &self.marks[k];
                if st.at + st.cap + tail <= limit {
                    last = Some(i);
                }
            }
        }
        for flag in keep.iter_mut().skip(last.map_or(0, |l| l + 1)) {
            *flag = false;
        }
        self.need = need as usize;
        let bloated = cursor as usize > compaction_threshold(self.need, n);
        if bloated {
            #[cfg(test)]
            crate::work::add(&crate::work::COMPACTIONS, 1);
            keep.iter_mut().for_each(|k| *k = false);
            for st in self.marks.values_mut() {
                st.shrunk |= st.cap > st.need();
                st.at = UNPLACED;
            }
            for (p, k) in preferred.iter_mut().zip(&self.seq) {
                *p = self.marks[k].preferred();
            }
        }
        let mut rest = vec![0u32; n];
        let mut until = vec![UNPLACED; n];
        let (mut sum, mut next) = (0u32, UNPLACED);
        for i in (0..n).rev() {
            rest[i] = sum;
            until[i] = next;
            if keep[i] {
                sum = 0;
                next = self.marks[&self.seq[i]].at;
            } else {
                sum += lens[i];
            }
        }
        if !bloated {
            for (i, k) in self.seq.iter().enumerate() {
                let st = &self.marks[k];
                if !keep[i] && st.at != UNPLACED {
                    let end = (st.at + st.shown).min(self.order.len() as u32);
                    for p in st.at..end {
                        put(&mut self.order, &mut self.dirty_order, p, BLANK);
                    }
                }
            }
        }
        let mut cursor = 0u32;
        for (i, k) in self.seq.iter().enumerate() {
            let st = self.marks.get_mut(k).expect("placed mark");
            let len = lens[i];
            if keep[i] && st.at >= cursor {
                cursor = st.at + st.cap;
                continue;
            }
            let room = until[i].saturating_sub(cursor).saturating_sub(rest[i]);
            let cap = if until[i] == UNPLACED { preferred[i] } else { preferred[i].min(room).max(len) };
            st.at = cursor;
            st.cap = cap;
            for (j, &p) in st.pool.iter().enumerate() {
                put(&mut self.order, &mut self.dirty_order, st.at + j as u32, p);
            }
            let blank_from = if bloated { st.at + len } else { (st.at + len).max(self.order.len() as u32) };
            for p in blank_from..st.at + st.cap {
                put(&mut self.order, &mut self.dirty_order, p, BLANK);
            }
            st.shown = len;
            cursor = st.at + st.cap;
        }
        self.order.truncate(cursor as usize);
    }

    fn reconcile_slots(&mut self, build: &Build, fades: Fades) -> bool {
        let generation = self.generation;
        let map = &mut self.slot_map;
        map.clear();
        map.push(0u16);
        let mut missing = 0usize;
        let mut seen = 0usize;
        let mut revived = false;
        let mut cancelled = false;
        for (key, t) in &build.slots {
            let Some(&idx) = self.slot_index.get(key) else {
                missing += 1;
                map.push(0);
                continue;
            };
            let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
            if !same_transform(&st.base, t) {
                st.base = *t;
                self.dirty_slots.push(u32::from(idx));
            }
            if st.exiting {
                st.exiting = false;
                if fades.enter > 0.0 {
                    st.rate = 1.0 / fades.enter;
                    queue(&mut self.moving, st, idx);
                } else {
                    st.fade = 1.0;
                    st.rate = 0.0;
                    cancelled = true;
                }
                self.dirty_slots.push(u32::from(idx));
                self.active_slots += 1;
                revived = true;
            }
            st.seen = generation;
            seen += 1;
            map.push(idx);
        }
        let mut unseen = self.active_slots - seen;
        if unseen > 0 {
            #[cfg(test)]
            crate::work::add(&crate::work::SLOT_SCANS, 1);
            self.active_slots = seen;
        }
        for i in 1..self.slots.len() {
            if unseen == 0 {
                break;
            }
            let Some(st) = &mut self.slots[i] else { continue };
            if st.seen == generation || st.exiting {
                continue;
            }
            unseen -= 1;
            st.exiting = true;
            self.dirty_slots.push(i as u32);
            if fades.exit > 0.0 {
                st.rate = -1.0 / fades.exit;
                queue(&mut self.moving, st, i as u16);
            } else {
                st.rate = 0.0;
                st.fade = 0.0;
                let key = st.key;
                self.slots[i] = None;
                self.slot_index.remove(&key);
                self.slot_free.push(i as u16);
                cancelled = true;
            }
        }
        if missing > 0 {
            self.active_slots += missing;
            if self.slot_free.len() + (SLOT_LIMIT + 1 - self.slots.len()) < missing {
                for st in self.slots.iter_mut().flatten().filter(|s| s.exiting) {
                    st.fade = 0.0;
                    st.rate = 0.0;
                }
                self.release_dead_slots();
                cancelled = true;
            }
        }
        if cancelled {
            let slots = &mut self.slots;
            self.moving.retain(|&i| match slots[usize::from(i)].as_mut() {
                Some(st) if st.rate != 0.0 => true,
                Some(st) => {
                    st.queued = false;
                    false
                }
                None => false,
            });
        }
        if missing == 0 {
            return revived;
        }
        let (fade, rate) = if fades.enter > 0.0 { (0.0, 1.0 / fades.enter) } else { (1.0, 0.0) };
        for (at, (key, t)) in build.slots.iter().enumerate() {
            if self.slot_map[at + 1] != 0 {
                continue;
            }
            let st = SlotState { key: *key, base: *t, nudge: Nudge::NONE, wave: None, fade, rate, exiting: false, queued: rate != 0.0, seen: generation, parent: 0 };
            let idx = match self.slot_free.pop() {
                Some(i) => {
                    self.slots[usize::from(i)] = Some(st);
                    i
                }
                None => {
                    self.slots.push(Some(st));
                    (self.slots.len() - 1) as u16
                }
            };
            self.slot_index.insert(*key, idx);
            self.dirty_slots.push(u32::from(idx));
            self.slot_map[at + 1] = idx;
            if rate != 0.0 {
                self.moving.push(idx);
            }
        }
        revived
    }

    fn ride_slots(&mut self, build: &Build) {
        let mut riding = Vec::with_capacity(build.rides.len());
        for (child, parent) in &build.rides {
            let (Some(&c), Some(&p)) = (self.slot_index.get(child), self.slot_index.get(parent)) else { continue };
            let st = self.slots[usize::from(c)].as_mut().expect("live slot");
            if st.parent != p {
                st.parent = p;
                self.dirty_slots.push(u32::from(c));
            }
            riding.push(c);
        }
        riding.sort_unstable();
        for &was in &self.riding {
            if riding.binary_search(&was).is_err()
                && let Some(st) = self.slots[usize::from(was)].as_mut()
                && st.parent != 0
                && !st.exiting
            {
                st.parent = 0;
                self.dirty_slots.push(u32::from(was));
            }
        }
        self.riding = riding;
    }

    fn release_dead_slots(&mut self) {
        #[cfg(test)]
        crate::work::add(&crate::work::SLOT_SCANS, 1);
        let mut released = false;
        for i in 1..self.slots.len() {
            let dead = self.slots[i].as_ref().is_some_and(|s| s.exiting && s.fade <= 0.0);
            if !dead {
                continue;
            }
            let st = self.slots[i].take().expect("dead slot");
            self.slot_index.remove(&st.key);
            self.slot_free.push(i as u16);
            for (at, rider) in self.slots.iter_mut().enumerate() {
                if let Some(rider) = rider.as_mut().filter(|rider| usize::from(rider.parent) == i) {
                    rider.parent = 0;
                    self.dirty_slots.push(at as u32);
                }
            }
            self.dirty_slots.push(i as u32);
            released = true;
        }
        if !released {
            return;
        }
        self.owned = std::cell::OnceCell::new();
        let slots = &self.slots;
        self.fading.retain(|f| slots[usize::from(f.hit.slot)].is_some());
        let marks = &mut self.marks;
        let free = &mut self.free;
        let order = &mut self.order;
        let dirty = &mut self.dirty_order;
        let need = &mut self.need;
        self.seq.retain(|key| {
            let st = &marks[key];
            let alive = st.slot == 0 || slots[usize::from(st.slot)].is_some();
            if !alive {
                let st = marks.remove(key).expect("retained mark");
                self.numbers.active.remove(key);
                if st.at != UNPLACED {
                    *need -= st.need() as usize;
                }
                if st.at != UNPLACED {
                    for p in st.at..(st.at + st.cap).min(order.len() as u32) {
                        put(order, dirty, p, BLANK);
                    }
                }
                free.extend(st.pool);
            }
            alive
        });
    }

    fn give_back(&mut self, key: Key, st: MarkState) {
        self.numbers.active.remove(&key);
        if st.at != UNPLACED {
            self.need -= st.need() as usize;
            let end = (st.at + st.shown).min(self.order.len() as u32);
            for p in st.at..end {
                put(&mut self.order, &mut self.dirty_order, p, BLANK);
            }
        }
        self.free.extend(st.pool);
    }

    fn retire(&mut self, keys: &KeyMap<()>) {
        self.owned = std::cell::OnceCell::new();
        self.seq.retain(|k| !keys.contains_key(k));
        let mut slots = Vec::new();
        for key in keys.keys() {
            if let Some(st) = self.marks.remove(key) {
                slots.push(st.slot);
                self.give_back(*key, st);
            }
        }
        self.fading.retain(|f| !slots.contains(&f.hit.slot));
    }

    pub fn advance(&mut self, dt: f32) {
        let mut any_dead = false;
        let mut crossed = false;
        let mut moving = std::mem::take(&mut self.moving);
        moving.retain(|&i| {
            #[cfg(test)]
            crate::work::add(&crate::work::MOTION_VISITS, 1);
            let Some(st) = self.slots[usize::from(i)].as_mut() else { return false };
            if st.rate == 0.0 {
                st.queued = false;
                return false;
            }
            let before = st.fade >= 0.5;
            st.fade = (st.fade + st.rate * dt).clamp(0.0, 1.0);
            crossed |= before != (st.fade >= 0.5);
            if (st.rate > 0.0 && st.fade >= 1.0) || (st.rate < 0.0 && st.fade <= 0.0) {
                st.rate = 0.0;
                st.queued = false;
            }
            any_dead |= st.exiting && st.fade <= 0.0;
            self.dirty_slots.push(u32::from(i));
            st.rate != 0.0
        });
        self.moving = moving;
        if crossed {
            self.pick_epoch = fresh_epoch();
        }
        if any_dead {
            self.bury();
        }
    }

    fn bury(&mut self) {
        self.release_dead_slots();
        let end = self.seq.iter().map(|k| &self.marks[k]).filter(|st| st.at != UNPLACED).map(|st| st.at + st.cap).max().unwrap_or(0);
        self.order.truncate(end as usize);
        if self.seq.len() == self.present && self.clips.len() > self.live_clips {
            self.clips.truncate(self.live_clips);
            self.clips_dirty = true;
        }
        self.compact_if_bloated();
    }

    pub fn hold_exit(&mut self, key: Key) -> bool {
        let Some(&idx) = self.slot_index.get(&key) else { return false };
        let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
        if !st.exiting {
            return false;
        }
        if st.fade < 1.0 || st.rate != 0.0 {
            st.fade = 1.0;
            st.rate = 0.0;
            self.dirty_slots.push(u32::from(idx));
        }
        true
    }

    pub fn end_exits(&mut self, keys: impl IntoIterator<Item = Key>) {
        let mut any = false;
        for key in keys {
            let Some(&idx) = self.slot_index.get(&key) else { continue };
            let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
            if st.exiting {
                st.fade = 0.0;
                st.rate = 0.0;
                any = true;
            }
        }
        if any {
            self.pick_epoch = fresh_epoch();
            self.semantics_epoch = fresh_epoch();
            self.bury();
            let slots = &self.slots;
            self.moving.retain(|&i| slots[usize::from(i)].is_some());
        }
    }

    fn compact_if_bloated(&mut self) {
        if self.order.len() > compaction_threshold(self.need, self.seq.len()) {
            self.place();
        }
    }

    pub fn set_transform(&mut self, key: Key, transform: Transform) -> bool {
        let Some(&idx) = self.slot_index.get(&key) else { return false };
        let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
        if !same_transform(&st.base, &transform) {
            st.base = transform;
            self.dirty_slots.push(u32::from(idx));
            self.pick_epoch = fresh_epoch();
            self.semantics_epoch = fresh_epoch();
            if let Some(owned) = self.owned.get_mut()
                && owned.slot_used.get(usize::from(idx)).copied().unwrap_or(false)
            {
                *owned.grid.get_mut() = None;
            }
        }
        true
    }

    pub fn set_nudge(&mut self, key: Key, nudge: Nudge) -> bool {
        let Some(&idx) = self.slot_index.get(&key) else { return false };
        let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
        if st.nudge != nudge {
            st.nudge = nudge;
            self.dirty_slots.push(u32::from(idx));
        }
        true
    }

    pub fn set_wave(&mut self, key: Key, wave: Option<Wave>) -> bool {
        let Some(&idx) = self.slot_index.get(&key) else { return false };
        let st = self.slots[usize::from(idx)].as_mut().expect("live slot");
        if !Wave::same(st.wave, wave) {
            st.wave = wave;
            self.dirty_slots.push(u32::from(idx));
        }
        true
    }

    pub fn wave(&self, key: Key) -> Option<Wave> {
        let idx = *self.slot_index.get(&key)?;
        self.slots[usize::from(idx)].as_ref().and_then(|s| s.wave)
    }

    pub fn pick_epoch(&self) -> u64 {
        self.pick_epoch
    }

    pub fn semantics_epoch(&self) -> u64 {
        self.semantics_epoch
    }

    pub fn transform(&self, key: Key) -> Option<Transform> {
        let idx = *self.slot_index.get(&key)?;
        self.slots[usize::from(idx)].as_ref().map(|s| s.base)
    }

    pub fn set_fraction(&mut self, fraction: f32) {
        if self.fraction != fraction {
            self.fraction = fraction;
            self.widget_dirty = true;
            self.pick_epoch = fresh_epoch();
        }
    }

    pub fn set_opacity(&mut self, opacity: f32) {
        if self.opacity != opacity {
            self.opacity = opacity;
            self.widget_dirty = true;
        }
    }

    pub fn is_settled(&self) -> bool {
        self.numbers.active.is_empty() && self.moving.iter().all(|&i| {
            #[cfg(test)]
            crate::work::add(&crate::work::MOTION_VISITS, 1);
            self.slots[usize::from(i)].as_ref().is_none_or(|s| s.rate == 0.0)
        })
    }

    pub(crate) fn slot_record(&self, i: usize) -> SlotRecord {
        match self.slots.get(i).and_then(Option::as_ref) {
            Some(st) => SlotRecord {
                translate: [st.base.translate.x, st.base.translate.y],
                scale: [st.base.scale.x, st.base.scale.y],
                opacity: st.base.opacity * st.fade,
                wave: st.wave.map_or([0.0, 0.0], |w| [w.low, w.period]),
                phase: st.wave.map_or(0.0, |w| w.phase),
                nudge: st.nudge.by,
                shade: st.nudge.shade,
                tint: st.nudge.tint,
                parent: u32::from(st.parent),
                pad: [0; 3],
            },
            None => SlotRecord::IDENTITY,
        }
    }

    fn slot_transform(&self, i: u16) -> Transform {
        let held = |i: u16| self.slots.get(usize::from(i)).and_then(Option::as_ref);
        let Some(st) = held(i) else { return Transform::IDENTITY };
        match held(st.parent).filter(|_| st.parent != 0) {
            Some(parent) => {
                let (p, c) = (parent.base, st.base);
                Transform { translate: Point::new(c.translate.x * p.scale.x + p.translate.x, c.translate.y * p.scale.y + p.translate.y), scale: Point::new(c.scale.x * p.scale.x, c.scale.y * p.scale.y), opacity: c.opacity * p.opacity }
            }
            None => st.base,
        }
    }

    pub fn patch(&mut self) -> Patch {
        let mut p = Patch::default();
        self.patch_into(&mut p);
        p
    }

    pub fn full_patch(&mut self) -> Patch {
        for &i in &self.free {
            if let Some(slot) = self.pool.get_mut(i as usize) {
                *slot = Record::default();
            }
        }
        let pool_len = self.pool.len() as u32;
        let order_len = self.order.len() as u32;
        let slot_len = self.slots.len() as u32;
        Patch {
            pool_len: Some(pool_len),
            record_runs: if pool_len > 0 { vec![Run { first: 0, count: pool_len }] } else { Vec::new() },
            records: self.pool.clone(),
            order_len: Some(order_len),
            order_runs: if order_len > 0 { vec![Run { first: 0, count: order_len }] } else { Vec::new() },
            order: self.order.clone(),
            slot_len: Some(slot_len),
            slot_runs: if slot_len > 0 { vec![Run { first: 0, count: slot_len }] } else { Vec::new() },
            slots: (0..slot_len).map(|s| self.slot_record(s as usize)).collect(),
            clips: Some(self.clips.clone()),
            widget: Some(WidgetState { fraction: self.fraction, opacity: self.opacity }),
        }
    }

    pub fn is_unsent(&self) -> bool {
        self.sent_pool_len == u32::MAX
    }

    pub fn reset_sent(&mut self) {
        self.sent_pool_len = u32::MAX;
        self.sent_order_len = u32::MAX;
        self.sent_slot_len = u32::MAX;
        self.dirty_records.clear();
        self.dirty_order.clear();
        self.dirty_order.extend(0..self.order.len() as u32);
        self.dirty_slots.clear();
        self.dirty_slots.extend(0..self.slots.len() as u32);
        self.clips_dirty = true;
        self.widget_dirty = true;
    }

    pub fn patch_into(&mut self, p: &mut Patch) {
        p.pool_len = None;
        p.record_runs.clear();
        p.records.clear();
        p.order_len = None;
        p.order_runs.clear();
        p.order.clear();
        p.slot_len = None;
        p.slot_runs.clear();
        p.slots.clear();
        p.clips = None;
        p.widget = None;
        let pool_len = self.pool.len() as u32;
        let unsent = self.sent_pool_len == u32::MAX;
        if pool_len != self.sent_pool_len {
            p.pool_len = Some(pool_len);
            self.sent_pool_len = pool_len;
        }
        let mut dirty = std::mem::take(&mut self.dirty_records);
        if unsent {
            for &i in &self.free {
                if let Some(slot) = self.pool.get_mut(i as usize) {
                    *slot = Record::default();
                }
            }
            dirty.clear();
            dirty.extend(0..pool_len);
        }
        dirty.sort_unstable();
        dirty.dedup();
        for_runs(&dirty, |first, count| {
            p.record_runs.push(Run { first, count });
            p.records.extend_from_slice(&self.pool[first as usize..(first + count) as usize]);
        });
        dirty.clear();
        self.dirty_records = dirty;

        let order_len = self.order.len() as u32;
        if order_len != self.sent_order_len {
            p.order_len = Some(order_len);
            self.sent_order_len = order_len;
        }
        let mut dirty = std::mem::take(&mut self.dirty_order);
        dirty.sort_unstable();
        dirty.dedup();
        dirty.retain(|&i| i < order_len);
        for_runs(&dirty, |first, count| {
            p.order_runs.push(Run { first, count });
            p.order.extend_from_slice(&self.order[first as usize..(first + count) as usize]);
        });
        dirty.clear();
        self.dirty_order = dirty;

        let slot_len = self.slots.len() as u32;
        if slot_len != self.sent_slot_len {
            p.slot_len = Some(slot_len);
            self.sent_slot_len = slot_len;
        }
        let mut ds = std::mem::take(&mut self.dirty_slots);
        ds.sort_unstable();
        ds.dedup();
        for_runs(&ds, |first, count| {
            p.slot_runs.push(Run { first, count });
            p.slots.extend((first..first + count).map(|s| self.slot_record(s as usize)));
        });
        ds.clear();
        self.dirty_slots = ds;

        if self.clips_dirty {
            p.clips = Some(self.clips.clone());
            self.clips_dirty = false;
        }
        if self.widget_dirty {
            p.widget = Some(WidgetState { fraction: self.fraction, opacity: self.opacity });
            self.widget_dirty = false;
        }
    }

    pub fn hit(&self, point: Point) -> Option<Key> {
        self.pick(point).map(|h| h.key)
    }

    fn owned_index(&self) -> &Owned {
        self.owned.get_or_init(|| {
            let mut owned = Owned::default();
            for key in &self.seq {
                let st = &self.marks[key];
                let Some(o) = st.owner else { continue };
                let start = owned.pool.len() as u32;
                let current = self.numbers.current(*key, st);
                for &i in current {
                    let slot = usize::from(self.pool[i as usize].slot);
                    if slot >= owned.slot_used.len() {
                        owned.slot_used.resize(slot + 1, false);
                    }
                    owned.slot_used[slot] = true;
                }
                owned.pool.extend_from_slice(current);
                let idx = owned.regions.len() as u32;
                owned.regions.push(Region { target: o.key, reach: o.reach, laid: st.laid, start, len: current.len() as u32 });
                let prev = owned.target_head.insert(o.key, idx).unwrap_or(u32::MAX);
                owned.target_next.push(prev);
            }
            owned
        })
    }

    fn region_bin_bounds(&self, owned: &Owned, region: &Region, fraction: Option<f32>) -> Option<Rect> {
        let mut last_glyph = None;
        self.records(owned, region)
            .filter_map(|r| {
                if !keep_glyph(r, &mut last_glyph) {
                    return None;
                }
                let t = self.slot_transform(r.slot);
                let b = crate::pick::bounds(r, &t, fraction, region.laid, region.reach)?;
                let clip = self.clip_rect(r.clip);
                if let Some(c) = clip
                    && (c.x1 <= c.x0 || c.y1 <= c.y0)
                {
                    return None;
                }
                let shown = clipped(b, clip);
                (shown.x1 >= shown.x0 && shown.y1 >= shown.y0).then_some(shown)
            })
            .reduce(|a, b| a.union(&b))
    }

    fn build_grid(&self, owned: &Owned, swept: bool) -> Grid {
        #[cfg(test)]
        crate::work::add(&crate::work::OWNED_GRID_BUILDS, 1);
        let fraction = if swept { None } else { Some(self.fraction) };
        let fraction_bits = self.fraction.to_bits();
        let mut bboxes = Vec::with_capacity(owned.regions.len());
        let mut bounds: Option<Rect> = None;
        for region in &owned.regions {
            let b = self.region_bin_bounds(owned, region, fraction);
            if let Some(rect) = b {
                bounds = Some(match bounds {
                    Some(acc) => acc.union(&rect),
                    None => rect,
                });
            }
            bboxes.push(b);
        }
        let Some(bounds) = bounds else {
            return Grid {
                bounds: Rect::default(),
                inv_cell: 0.0,
                cols: 0,
                rows: 0,
                offsets: Vec::new(),
                entries: Vec::new(),
                overflow: Vec::new(),
                swept,
                fraction_bits,
            };
        };
        let w = bounds.width().max(1.0);
        let h = bounds.height().max(1.0);
        let area = (f64::from(w) * f64::from(h)).max(1.0);
        let cell = TARGET_CELL_PX
            .max((area / MAX_GRID_CELLS as f64).sqrt() as f32)
            .max(w / MAX_GRID_CELLS as f32)
            .max(h / MAX_GRID_CELLS as f32);
        let inv_cell = 1.0 / cell;
        let cols = ((w * inv_cell).ceil() as u32).max(1);
        let rows = ((h * inv_cell).ceil() as u32).max(1);
        let total_cells = (cols as usize) * (rows as usize);
        let cell_span = |b: Rect| {
            let x0 = (((b.x0 - bounds.x0) * inv_cell).floor() as i64).clamp(0, i64::from(cols) - 1) as u32;
            let x1 = (((b.x1 - bounds.x0) * inv_cell).floor() as i64).clamp(0, i64::from(cols) - 1) as u32;
            let y0 = (((b.y0 - bounds.y0) * inv_cell).floor() as i64).clamp(0, i64::from(rows) - 1) as u32;
            let y1 = (((b.y1 - bounds.y0) * inv_cell).floor() as i64).clamp(0, i64::from(rows) - 1) as u32;
            (x0, x1, y0, y1)
        };
        let mut counts = vec![0u32; total_cells];
        let mut overflow = Vec::new();
        for (idx, b) in bboxes.iter().enumerate() {
            let Some(b) = *b else { continue };
            let (x0, x1, y0, y1) = cell_span(b);
            let span = (x1 - x0 + 1) as usize * (y1 - y0 + 1) as usize;
            if span > MAX_REGION_CELLS {
                overflow.push(idx as u32);
                continue;
            }
            for cy in y0..=y1 {
                let row = (cy * cols) as usize;
                for cx in x0..=x1 {
                    counts[row + cx as usize] += 1;
                }
            }
        }
        let mut offsets = Vec::with_capacity(total_cells + 1);
        let mut total_entries = 0u32;
        for c in counts {
            offsets.push(total_entries);
            total_entries += c;
        }
        offsets.push(total_entries);
        let mut cursor = offsets[..total_cells].to_vec();
        let mut entries = vec![0u32; total_entries as usize];
        for (idx, b) in bboxes.iter().enumerate() {
            let Some(b) = *b else { continue };
            let (x0, x1, y0, y1) = cell_span(b);
            let span = (x1 - x0 + 1) as usize * (y1 - y0 + 1) as usize;
            if span > MAX_REGION_CELLS {
                continue;
            }
            for cy in y0..=y1 {
                let row = (cy * cols) as usize;
                for cx in x0..=x1 {
                    let c = row + cx as usize;
                    entries[cursor[c] as usize] = idx as u32;
                    cursor[c] += 1;
                }
            }
        }
        Grid { bounds, inv_cell, cols, rows, offsets, entries, overflow, swept, fraction_bits }
    }

    fn ensure_grid(&self, owned: &Owned) {
        let use_swept = (0.0..=1.0).contains(&self.fraction);
        let fbits = self.fraction.to_bits();
        let needs = match owned.grid.borrow().as_ref() {
            None => true,
            Some(g) if use_swept => !g.swept,
            Some(g) => g.swept || g.fraction_bits != fbits,
        };
        if needs {
            let built = self.build_grid(owned, use_swept);
            *owned.grid.borrow_mut() = Some(built);
        }
    }

    fn records<'a>(&'a self, owned: &'a Owned, region: &Region) -> impl Iterator<Item = &'a Record> + 'a {
        owned.pool[region.start as usize..(region.start + region.len) as usize].iter().map(|&i| &self.pool[i as usize])
    }

    fn holding(&self, owned: &Owned, region: &Region, point: Point) -> Option<Transform> {
        #[cfg(test)]
        {
            crate::work::add(&crate::work::HIT_TESTS, 1);
            crate::work::add(&crate::work::OWNED_PICK_VISITS, 1);
        }
        let mut last_glyph = None;
        self.records(owned, region).find_map(|r| {
            if !keep_glyph(r, &mut last_glyph) {
                return None;
            }
            let t = self.slot_transform(r.slot);
            let held = self.takes_input(r.slot) && self.clip_rect(r.clip).is_none_or(|c| c.contains(point)) && crate::pick::holds(r, &t, self.fraction, region.laid, region.reach, point);
            held.then_some(t)
        })
    }

    fn region_extent(&self, owned: &Owned, region: &Region) -> Option<Rect> {
        let mut last_glyph = None;
        self.records(owned, region)
            .filter(|r| keep_glyph(r, &mut last_glyph) && self.takes_input(r.slot))
            .filter_map(|r| {
                let t = self.slot_transform(r.slot);
                let b = crate::pick::reach_extent(r, &t, self.fraction, region.laid, region.reach)?;
                let clip = self.clip_rect(r.clip);
                let shown = clipped(b, clip);
                (!shown.is_empty() && clip.is_none_or(|c| meets(r, &t, self.fraction, c))).then_some(shown)
            })
            .reduce(|a, b| a.union(&b))
    }

    fn owned_extent(&self, key: Key) -> Option<Rect> {
        let owned = self.owned_index();
        let Some(&head) = owned.target_head.get(&key) else { return None };
        {
            let mut cache = owned.extents.borrow_mut();
            if cache.epoch != self.pick_epoch {
                cache.values.clear();
                cache.epoch = self.pick_epoch;
            }
            if let Some(&cached) = cache.values.get(&key) {
                return cached;
            }
        }
        let mut cur = head;
        let mut acc: Option<Rect> = None;
        while cur != u32::MAX {
            #[cfg(test)]
            crate::work::add(&crate::work::OWNED_EXTENT_VISITS, 1);
            if let Some(ext) = self.region_extent(owned, &owned.regions[cur as usize]) {
                acc = Some(match acc {
                    Some(a) => a.union(&ext),
                    None => ext,
                });
            }
            cur = owned.target_next[cur as usize];
        }
        let mut cache = owned.extents.borrow_mut();
        if cache.epoch == self.pick_epoch {
            cache.values.insert(key, acc);
        }
        acc
    }

    pub fn pick(&self, point: Point) -> Option<Hit> {
        if !(point.x.is_finite() && point.y.is_finite()) {
            return None;
        }
        let owned = self.owned_index();
        if !owned.regions.is_empty() && self.fraction.is_finite() {
            self.ensure_grid(owned);
            let grid_ref = owned.grid.borrow();
            if let Some(grid) = grid_ref.as_ref()
                && grid.cols > 0
                && point.x >= grid.bounds.x0
                && point.x <= grid.bounds.x1
                && point.y >= grid.bounds.y0
                && point.y <= grid.bounds.y1
            {
                let cx = (((point.x - grid.bounds.x0) * grid.inv_cell).floor() as i64).clamp(0, i64::from(grid.cols) - 1) as u32;
                let cy = (((point.y - grid.bounds.y0) * grid.inv_cell).floor() as i64).clamp(0, i64::from(grid.rows) - 1) as u32;
                let c = (cy * grid.cols + cx) as usize;
                let bin = &grid.entries[grid.offsets[c] as usize..grid.offsets[c + 1] as usize];
                let over = &grid.overflow[..];
                let mut bi = bin.len();
                let mut oi = over.len();
                while bi > 0 || oi > 0 {
                    let idx = match (bi > 0, oi > 0) {
                        (true, true) if bin[bi - 1] > over[oi - 1] => {
                            bi -= 1;
                            bin[bi]
                        }
                        (true, false) => {
                            bi -= 1;
                            bin[bi]
                        }
                        _ => {
                            oi -= 1;
                            over[oi]
                        }
                    };
                    let region = &owned.regions[idx as usize];
                    if let Some(t) = self.holding(owned, region, point) {
                        drop(grid_ref);
                        let local = Point::new((point.x - t.translate.x) / t.scale.x, (point.y - t.translate.y) / t.scale.y);
                        let rect = self.owned_extent(region.target).unwrap_or(Rect::new(point.x, point.y, point.x, point.y));
                        return Some(Hit { key: region.target, rect, local });
                    }
                }
            }
        }
        self.regions().find_map(|(h, clip)| self.posed(h, clip, point))
    }

    #[cfg(test)]
    pub(crate) fn pick_linear_oracle(&self, point: Point) -> Option<Hit> {
        let owned = self.owned_index();
        for region in owned.regions.iter().rev() {
            let held = self.records(owned, region).find_map(|r| {
                let t = self.slot_transform(r.slot);
                let ok = self.takes_input(r.slot) && self.clip_rect(r.clip).is_none_or(|c| c.contains(point)) && crate::pick::holds(r, &t, self.fraction, region.laid, region.reach, point);
                ok.then_some(t)
            });
            if let Some(t) = held {
                let local = Point::new((point.x - t.translate.x) / t.scale.x, (point.y - t.translate.y) / t.scale.y);
                let rect = owned
                    .regions
                    .iter()
                    .filter(|r| r.target == region.target)
                    .filter_map(|r| self.region_extent(owned, r))
                    .reduce(|a, b| a.union(&b))
                    .unwrap_or(Rect::new(point.x, point.y, point.x, point.y));
                return Some(Hit { key: region.target, rect, local });
            }
        }
        self.regions().find_map(|(h, clip)| {
            if !self.takes_input(h.slot) || clip.is_some_and(|c| !c.contains(point)) {
                return None;
            }
            let t = self.slot_transform(h.slot);
            let rect = transform_rect(&t, rect_at(h.rect, self.fraction));
            if !rect.contains(point) {
                return None;
            }
            let local = Point::new((point.x - t.translate.x) / t.scale.x, (point.y - t.translate.y) / t.scale.y);
            if !(local.x.is_finite() && local.y.is_finite()) {
                return None;
            }
            Some(Hit { key: h.key, rect: clipped(rect, clip), local })
        })
    }

    fn regions(&self) -> impl Iterator<Item = (&BuiltHit, Option<Rect>)> + '_ {
        (0..=self.items.len()).rev().flat_map(move |above| {
            let (lo, hi) = (self.fading.partition_point(|f| (f.above as usize) < above), self.fading.partition_point(|f| (f.above as usize) <= above));
            let leaving = self.fading[lo..hi].iter().rev().map(|f| (&f.hit, f.clip));
            let own = above.checked_sub(1).map_or(&[][..], |i| &self.items[i].hits[..]);
            leaving.chain(own.iter().rev().map(move |h| (h, self.clip_rect(h.clip))))
        })
    }

    fn takes_input(&self, slot: u16) -> bool {
        self.slots.get(usize::from(slot)).and_then(Option::as_ref).is_none_or(|s| s.fade >= 0.5)
    }

    pub fn extent(&self, key: Key) -> Option<Rect> {
        self.owned_extent(key).or_else(|| self.regions().filter(|(h, _)| h.key == key).find_map(|(h, clip)| self.free_extent(h, clip)))
    }

    fn free_extent(&self, h: &BuiltHit, clip: Option<Rect>) -> Option<Rect> {
        if !self.takes_input(h.slot) {
            return None;
        }
        let t = self.slot_transform(h.slot);
        let rect = clipped(transform_rect(&t, rect_at(h.rect, self.fraction)), clip);
        (!rect.is_empty()).then_some(rect)
    }

    fn posed(&self, h: &BuiltHit, clip: Option<Rect>, point: Point) -> Option<Hit> {
        #[cfg(test)]
        crate::work::add(&crate::work::HIT_TESTS, 1);
        if !self.takes_input(h.slot) || clip.is_some_and(|c| !c.contains(point)) {
            return None;
        }
        let t = self.slot_transform(h.slot);
        let rect = transform_rect(&t, rect_at(h.rect, self.fraction));
        if !rect.contains(point) {
            return None;
        }
        let local = Point::new((point.x - t.translate.x) / t.scale.x, (point.y - t.translate.y) / t.scale.y);
        if !(local.x.is_finite() && local.y.is_finite()) {
            return None;
        }
        Some(Hit { key: h.key, rect: clipped(rect, clip), local })
    }

    fn region_holds(&self, owned: &Owned, region: &Region, point: Point) -> bool {
        let mut last_glyph = None;
        self.records(owned, region).any(|r| {
            keep_glyph(r, &mut last_glyph)
                && self.takes_input(r.slot)
                && self.clip_rect(r.clip).is_none_or(|c| c.contains(point))
                && crate::pick::holds(r, &self.slot_transform(r.slot), self.fraction, region.laid, region.reach, point)
        })
    }

    pub fn owned_points(&self) -> Vec<(Point, Key)> {
        let owned = self.owned_index();
        if owned.regions.is_empty() {
            return Vec::new();
        }
        let grid_ref = if self.fraction.is_finite() {
            self.ensure_grid(owned);
            Some(owned.grid.borrow())
        } else {
            None
        };
        let grid = grid_ref.as_deref().and_then(Option::as_ref);
        let mut out = Vec::new();
        for (ri, region) in owned.regions.iter().enumerate() {
            let ri_u32 = ri as u32;
            let mut last_glyph = None;
            for r in self.records(owned, region) {
                if !keep_glyph(r, &mut last_glyph) || !self.takes_input(r.slot) {
                    continue;
                }
                let t = self.slot_transform(r.slot);
                let Some(samples) = crate::pick::samples(r, &t, self.fraction, region.laid) else { continue };
                let clip = self.clip_rect(r.clip);
                for p in samples {
                    if !clip.is_none_or(|c| c.contains(p)) || !crate::pick::holds(r, &t, self.fraction, region.laid, crate::Reach::EXACT, p) {
                        continue;
                    }
                    let covered = match grid {
                        Some(grid) => {
                            if grid.cols > 0
                                && p.x >= grid.bounds.x0
                                && p.x <= grid.bounds.x1
                                && p.y >= grid.bounds.y0
                                && p.y <= grid.bounds.y1
                            {
                                let cx = (((p.x - grid.bounds.x0) * grid.inv_cell).floor() as i64).clamp(0, i64::from(grid.cols) - 1) as u32;
                                let cy = (((p.y - grid.bounds.y0) * grid.inv_cell).floor() as i64).clamp(0, i64::from(grid.rows) - 1) as u32;
                                let c = (cy * grid.cols + cx) as usize;
                                let bin = &grid.entries[grid.offsets[c] as usize..grid.offsets[c + 1] as usize];
                                let check = |slice: &[u32]| {
                                    slice.iter().rev().take_while(|&&idx| idx > ri_u32).any(|&idx| {
                                        let q = &owned.regions[idx as usize];
                                        q.target != region.target && self.region_holds(owned, q, p)
                                    })
                                };
                                check(bin) || check(&grid.overflow)
                            } else {
                                false
                            }
                        }
                        None => owned.regions[ri + 1..].iter().any(|q| q.target != region.target && self.region_holds(owned, q, p)),
                    };
                    if !covered {
                        out.push((p, region.target));
                    }
                }
            }
        }
        out
    }

    pub fn painted(&self) -> Vec<Painted> {
        use crate::record::{flag, kind};
        let mut out = Vec::new();
        for (key, st) in &self.marks {
            if st.exiting {
                continue;
            }
            for (at, &i) in st.pool.iter().enumerate() {
                let r = &self.pool[i as usize];
                if r.flags & flag::RAMP != 0 {
                    continue;
                }
                let second = if r.kind == kind::RECT && r.b[1] <= 0.0 { 0 } else { r.color2 };
                out.push(Painted { key: *key, at: at as u32, inks: [r.color, second] });
            }
        }
        out
    }

    pub fn painted_bounds(&self, key: Key) -> Option<(Rect, f32)> {
        use crate::record::kind;
        let st = self.marks.get(&key).filter(|st| !st.exiting)?;
        let mut whole: Option<Rect> = None;
        let mut radius = 0.0;
        for &i in &st.pool {
            let r = &self.pool[i as usize];
            let t = self.slot_transform(r.slot);
            let Some(rect) = crate::pick::bounds(r, &t, Some(self.fraction), st.laid, crate::Reach::EXACT) else { continue };
            let rect = clipped(rect, self.clip_rect(r.clip));
            if rect.is_empty() {
                continue;
            }
            if whole.is_none() && r.kind == kind::RECT {
                radius = r.b[0];
            }
            whole = Some(whole.map_or(rect, |held| Rect::new(held.x0.min(rect.x0), held.y0.min(rect.y0), held.x1.max(rect.x1), held.y1.max(rect.y1))));
        }
        whole.map(|rect| (rect, radius))
    }

    pub fn hit_keys(&self) -> impl Iterator<Item = Key> + '_ {
        let owned = self.owned_index().regions.iter().map(|r| r.target);
        owned.chain(self.items.iter().flat_map(|it| it.hits.iter().map(|h| h.key))).chain(self.fading.iter().map(|f| f.hit.key))
    }

    pub fn hit_key_count(&self) -> usize {
        let owned = if let Some(owned) = self.owned.get() {
            owned.regions.len()
        } else {
            self.marks.values().filter(|st| st.owner.is_some()).count()
        };
        owned + self.items.iter().map(|it| it.hits.len()).sum::<usize>() + self.fading.len()
    }

    pub fn clock(&self) -> Option<i32> {
        self.clock
    }

    pub fn set_clock(&mut self, hour: i32) {
        if self.clock != Some(hour) {
            self.clock = Some(hour);
            self.semantics_epoch = fresh_epoch();
        }
    }

    pub fn semantics(&self) -> Vec<Node> {
        let resolved = self.resolved();
        let nodes = self.items.iter().flat_map(|it| &it.nodes);
        nodes
            .enumerate()
            .map(|(i, n)| {
                let mut bounds = transform_rect(&self.slot_transform(n.slot), n.node.bounds);
                if let Some(c) = self.clip_rect(n.clip) {
                    let (x0, y0) = (bounds.x0.max(c.x0), bounds.y0.max(c.y0));
                    bounds = Rect::new(x0, y0, bounds.x1.min(c.x1).max(x0), bounds.y1.min(c.y1).max(y0));
                }
                let hour = match resolved.hours[i] {
                    Some(crate::semantics::CLOCK) => self.clock,
                    hour => hour,
                };
                Node { bounds, parent: resolved.parents[i].map(NodeId::listed), hour, ..n.node.clone() }
            })
            .collect()
    }

    pub fn draw_iter(&self) -> impl Iterator<Item = (Record, SlotRecord)> + '_ {
        self.order.iter().filter(|&&i| i != BLANK).map(|&i| {
            let r = self.pool[i as usize];
            let s = self.slot_record(usize::from(r.slot));
            (r, if s.parent == 0 { s } else { s.riding(&self.slot_record(s.parent as usize)) })
        })
    }

    pub fn draw_list(&self) -> Vec<(Record, SlotRecord)> {
        self.draw_iter().collect()
    }
}

fn keep_glyph(r: &Record, last: &mut Option<(u16, u16, u8, [u32; 4])>) -> bool {
    use crate::record::flag;
    if r.kind != crate::record::kind::GLYPH {
        return true;
    }
    let key = (r.slot, r.clip, r.flags & (flag::TWO_STATE | flag::HORIZONTAL_SUBPIXEL), [r.a[0].to_bits(), r.a[1].to_bits(), r.f[0].to_bits(), r.f[1].to_bits()]);
    if *last == Some(key) {
        return false;
    }
    *last = Some(key);
    true
}

pub(crate) fn compaction_threshold(need: usize, marks: usize) -> usize {
    2 * (need + marks) + 64
}

fn cut_cycles(parents: &mut [Option<u32>]) -> Vec<usize> {
    const NEW: u8 = 0;
    const WALKING: u8 = 1;
    const DONE: u8 = 2;
    let mut state = vec![NEW; parents.len()];
    let mut path = Vec::new();
    let mut cycles = Vec::new();
    for start in 0..parents.len() {
        if state[start] != NEW {
            continue;
        }
        let mut i = start;
        loop {
            #[cfg(test)]
            crate::work::add(&crate::work::ANCESTORS, 1);
            state[i] = WALKING;
            path.push(i);
            let Some(p) = parents[i].map(|p| p as usize) else { break };
            match state[p] {
                NEW => i = p,
                WALKING => {
                    let from = path.iter().rposition(|&q| q == p).expect("a walking node is on the path");
                    let cut = path[from..].iter().copied().max().expect("a cycle has a node");
                    parents[cut] = None;
                    cycles.push(cut);
                    break;
                }
                _ => break,
            }
        }
        for q in path.drain(..) {
            state[q] = DONE;
        }
    }
    cycles
}

fn inherited_hours(nodes: &[&BuiltNode], parents: &[Option<u32>]) -> Vec<Option<i32>> {
    let mut hours: Vec<Option<Option<i32>>> = vec![None; nodes.len()];
    let mut path = Vec::new();
    for start in 0..nodes.len() {
        let mut i = start;
        let hour = loop {
            if let Some(h) = hours[i] {
                break h;
            }
            #[cfg(test)]
            crate::work::add(&crate::work::ANCESTORS, 1);
            if let Some(h) = nodes[i].node.hour {
                hours[i] = Some(Some(h));
                break Some(h);
            }
            path.push(i);
            match parents[i] {
                Some(p) => i = p as usize,
                None => break None,
            }
        };
        for q in path.drain(..) {
            hours[q] = Some(hour);
        }
    }
    hours.into_iter().map(Option::flatten).collect()
}

#[derive(Clone, Debug)]
struct Resolved {
    parents: Vec<Option<u32>>,
    hours: Vec<Option<i32>>,
    faults: Vec<Fault>,
}

fn fill(item: &mut ItemState, hits: &[BuiltHit], nodes: &mut impl Iterator<Item = BuiltNode>, r: &ItemRanges, map: &[u16]) {
    item.hits.clear();
    item.hits.extend(hits[r.hits.clone()].iter().map(|h| BuiltHit { slot: map[usize::from(h.slot)], ..*h }));
    item.nodes.clear();
    item.nodes.extend(nodes.by_ref().take(r.nodes.len()).map(|n| BuiltNode { slot: map[usize::from(n.slot)], ..n }));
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

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    pub key: Key,
    pub rect: Rect,
    pub local: Point,
}

fn clipped(r: Rect, clip: Option<Rect>) -> Rect {
    clip.map_or(r, |c| Rect::new(r.x0.max(c.x0), r.y0.max(c.y0), r.x1.min(c.x1), r.y1.min(c.y1)))
}

fn band_meets(x: (f32, f32), edges: BandEdges, curvature: f32, t: &Transform, clip: Rect) -> bool {
    let px = |v: f32| v * t.scale.x + t.translate.x;
    let py = |v: f32| v * t.scale.y + t.translate.y;
    let (x0, x1) = (px(x.0), px(x.1));
    let (bx0, bx1) = (x0.min(x1), x0.max(x1));
    let (ox0, ox1) = (bx0.max(clip.x0), bx1.min(clip.x1));
    if !(ox0 < ox1) {
        return false;
    }
    let ease = |v: f32| crate::builder::band_ease((v - x0) / (x1 - x0), curvature).0;
    let (ea, eb) = (ease(ox0), ease(ox1));
    let e = BandEdges { a0: py(edges.a0), a1: py(edges.a1), b0: py(edges.b0), b1: py(edges.b1) };
    let (upper, lower) = if e.a0 <= e.a1 && e.b0 <= e.b1 { ((e.a0, e.b0 - e.a0), (e.a1, e.b1 - e.a1)) } else { ((e.a1, e.b1 - e.a1), (e.a0, e.b0 - e.a0)) };
    let above = (clip.y1 - upper.0, -upper.1);
    let below = (lower.0 - clip.y0, lower.1);
    let thick = (lower.0 - upper.0, lower.1 - upper.1);
    affine_positive_somewhere((ea.min(eb), ea.max(eb)), &[above, below, thick])
}

fn affine_positive_somewhere(range: (f32, f32), terms: &[(f32, f32)]) -> bool {
    let ((mut lo, mut lo_open), (mut hi, mut hi_open)) = ((range.0, false), (range.1, false));
    for &(p, q) in terms {
        if q == 0.0 {
            if p <= 0.0 {
                return false;
            }
            continue;
        }
        let root = -p / q;
        if q > 0.0 && root >= lo {
            (lo, lo_open) = (root, true);
        } else if q < 0.0 && root <= hi {
            (hi, hi_open) = (root, true);
        }
    }
    lo < hi || (lo == hi && !lo_open && !hi_open)
}

fn sector_meets(c: Point, radii: (f32, f32), lo: f32, span: f32, clip: Rect) -> bool {
    use std::f32::consts::TAU;
    let (r0, r1) = (radii.0.max(0.0), radii.1);
    if !(r1 > r0 && span > 0.0 && clip.x0 < clip.x1 && clip.y0 < clip.y1) {
        return false;
    }
    let near = Point::new((clip.x0 - c.x).max(0.0).max(c.x - clip.x1), (clip.y0 - c.y).max(0.0).max(c.y - clip.y1));
    let far = Point::new((c.x - clip.x0).abs().max((clip.x1 - c.x).abs()), (c.y - clip.y0).abs().max((clip.y1 - c.y).abs()));
    if near.x.hypot(near.y) > r1 || far.x.hypot(far.y) <= r0 {
        return false;
    }
    if span >= TAU {
        return true;
    }
    let lo = lo.rem_euclid(TAU);
    let hi = lo + span;
    let within = |dx: f32, dy: f32| (dy.atan2(dx) - lo).rem_euclid(TAU) <= span;
    let holds = |p: Point| p.x >= clip.x0 && p.x <= clip.x1 && p.y >= clip.y0 && p.y <= clip.y1;
    let corners = [Point::new(clip.x0, clip.y0), Point::new(clip.x1, clip.y0), Point::new(clip.x1, clip.y1), Point::new(clip.x0, clip.y1)];
    if corners.iter().any(|p| {
        let (dx, dy) = (p.x - c.x, p.y - c.y);
        let r = dx.hypot(dy);
        r >= r0 && r <= r1 && within(dx, dy)
    }) {
        return true;
    }
    let at = |a: f32, r: f32| Point::new(c.x + r * a.cos(), c.y + r * a.sin());
    for a in [lo, hi] {
        let (p, q) = (at(a, r0), at(a, r1));
        if holds(p) || holds(q) || segment_meets(p, q, clip) {
            return true;
        }
    }
    for r in [r0, r1].into_iter().filter(|r| *r > 0.0) {
        for x in [clip.x0, clip.x1] {
            let h = r * r - (x - c.x) * (x - c.x);
            if h >= 0.0 && [h.sqrt(), -h.sqrt()].into_iter().any(|s| (clip.y0..=clip.y1).contains(&(c.y + s)) && within(x - c.x, s)) {
                return true;
            }
        }
        for y in [clip.y0, clip.y1] {
            let h = r * r - (y - c.y) * (y - c.y);
            if h >= 0.0 && [h.sqrt(), -h.sqrt()].into_iter().any(|s| (clip.x0..=clip.x1).contains(&(c.x + s)) && within(s, y - c.y)) {
                return true;
            }
        }
    }
    false
}

fn segment_meets(p: Point, q: Point, clip: Rect) -> bool {
    let (dx, dy) = (q.x - p.x, q.y - p.y);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (step, room) in [(-dx, p.x - clip.x0), (dx, clip.x1 - p.x), (-dy, p.y - clip.y0), (dy, clip.y1 - p.y)] {
        if step == 0.0 {
            if room < 0.0 {
                return false;
            }
        } else {
            let t = room / step;
            if step < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
    }
    t0 <= t1
}

fn meets(r: &Record, t: &Transform, fraction: f32, clip: Rect) -> bool {
    use crate::record::{flag, kind};
    let a: [f32; 4] = if r.flags & flag::TWO_STATE != 0 { std::array::from_fn(|i| crate::pick::lerp(r.f[i], r.a[i], fraction)) } else { r.a };
    match r.kind {
        kind::SECTOR => sector_meets(t.apply(Point::new(r.b[0], r.b[1])), (a[0], a[1]), a[2].min(a[3]), (a[3] - a[2]).abs(), clip),
        kind::BAND => band_meets((r.b[0], r.b[1]), BandEdges { a0: a[0], a1: a[1], b0: a[2], b1: a[3] }, r.b[2], t, clip),
        _ => true,
    }
}

fn rect_at(r: Tween<Rect>, f: f32) -> Rect {
    let l = |a, b| crate::pick::lerp(a, b, f);
    Rect::new(l(r.from.x0, r.to.x0), l(r.from.y0, r.to.y0), l(r.from.x1, r.to.x1), l(r.from.y1, r.to.y1))
}

pub(crate) fn arc_extent(c: Point, radii: (f32, f32), lo: f32, hi: f32) -> Rect {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (r0, r1) = radii;
    if !(r1 > r0 && hi > lo) {
        return Rect::new(c.x, c.y, c.x, c.y);
    }
    if hi - lo >= TAU {
        return Rect::new(c.x - r1, c.y - r1, c.x + r1, c.y + r1);
    }
    let span = hi - lo;
    let lo = lo.rem_euclid(TAU);
    let hi = lo + span;
    let mut out = Rect::new(f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut take = |a: f32, r: f32| {
        let (x, y) = (c.x + r * a.cos(), c.y + r * a.sin());
        out = Rect::new(out.x0.min(x), out.y0.min(y), out.x1.max(x), out.y1.max(y));
    };
    for a in [lo, hi] {
        take(a, r0.max(0.0));
        take(a, r1);
    }
    let first = (lo / FRAC_PI_2).ceil() as i32;
    for k in first..=first + 4 {
        let a = k as f32 * FRAC_PI_2;
        if a >= hi {
            break;
        }
        take(a, r1);
    }
    out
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
            self.order.resize(n as usize, BLANK);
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

    pub fn draw_iter(&self) -> impl Iterator<Item = (Record, SlotRecord)> + '_ {
        self.order
            .iter()
            .filter(|&&i| i != BLANK)
            .map(|&i| {
                let r = self.pool[i as usize];
                (r, self.slot(r.slot))
            })
    }

    pub fn draw_list(&self) -> Vec<(Record, SlotRecord)> {
        self.draw_iter().collect()
    }

    pub fn slot(&self, i: u16) -> SlotRecord {
        let held = |i: usize| self.slots.get(i).copied();
        let Some(s) = held(usize::from(i)) else { return SlotRecord::IDENTITY };
        match held(s.parent as usize).filter(|_| s.parent != 0) {
            Some(parent) => s.riding(&parent),
            None => s,
        }
    }
}
