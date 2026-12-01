use crate::fault::{Fault, FaultKind, Faults};
use crate::builder::{CLIP_LIMIT, clip_bits, Build, BuiltHit, BuiltNode, HitShape, ItemRanges, Owner, SLOT_LIMIT, SceneBuilder, Stamp, ranges};
use crate::key::KeyMap;
use crate::record::{Record, SlotRecord};
use crate::semantics::{Node, NodeId};
use crate::{BandHit, Key, Point, Rect, Transform, Tween};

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
    fade: f32,
    rate: f32,
    exiting: bool,
    queued: bool,
    seen: u64,
}

#[derive(Clone, Debug)]
struct MarkState {
    pool: Vec<u32>,
    group: Option<Key>,
    slot: u16,
    text: bool,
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
        len + if self.text { len / 4 + 2 } else { 0 }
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
    active_slots: usize,
    slot_index: KeyMap<u16>,
    slot_free: Vec<u16>,
    slot_map: Vec<u16>,
    clips: Vec<Rect>,
    live_clips: usize,
    fraction: f32,
    opacity: f32,
    generation: u64,
    pick_epoch: u64,
    stats: ReconcileStats,
    faults: Vec<Fault>,
    resolved: std::cell::OnceCell<Resolved>,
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
            active_slots: 0,
            slot_index: KeyMap::default(),
            slot_free: Vec::new(),
            slot_map: Vec::new(),
            clips: Vec::new(),
            live_clips: 0,
            fraction: 1.0,
            opacity: 1.0,
            generation: 0,
            pick_epoch: 0,
            stats: ReconcileStats::default(),
            faults: Vec::new(),
            resolved: std::cell::OnceCell::new(),
            dirty_records: vec![BLANK],
            dirty_order: Vec::new(),
            dirty_slots: vec![0],
            clips_dirty: true,
            widget_dirty: true,
            sent_pool_len: u32::MAX,
            sent_order_len: 0,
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
        builder.commit();
    }

    fn apply(&mut self, build: &mut Build, fades: Fades) {
        self.generation += 1;
        self.pick_epoch += 1;
        let generation = self.generation;
        let revived = self.reconcile_slots(build, fades);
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
        self.resolved = std::cell::OnceCell::new();
        let Build { marks: built, records, items: built_items, fresh, .. } = &*build;
        for &ii in fresh {
            let ii = ii as usize;
            let group = built_items[ii].group.map(|g| g.0);
            for m in &built[ranges(built_items, ends, ii).marks] {
            let slot = self.slot_map[usize::from(m.slot)];
            let recs = &records[m.start as usize..(m.start + m.len) as usize];
            let text = m.text;
            let st = self.marks.entry(m.key).or_insert_with(|| MarkState { pool: Vec::new(), group, slot, text, exiting: false, seen: 0, at: UNPLACED, cap: 0, shown: 0, floor: 0, shrunk: false, owner: None, laid: None });
            let kept_len = st.pool.len().min(recs.len()) as u32;
            let placed = st.at != UNPLACED;
            let before = if placed { st.need() as usize } else { 0 };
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
                r.slot = self.slot_map[usize::from(r.slot)];
                let cur = &mut self.pool[i as usize];
                if bytemuck::bytes_of(cur) != bytemuck::bytes_of(&r) {
                    *cur = r;
                    self.dirty_records.push(i);
                }
            }
            st.group = group;
            st.slot = slot;
            st.text = m.text;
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
                self.give_back(st);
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
            let st = SlotState { key: *key, base: *t, fade, rate, exiting: false, queued: rate != 0.0, seen: generation };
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
            self.dirty_slots.push(i as u32);
            released = true;
        }
        if !released {
            return;
        }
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

    fn give_back(&mut self, st: MarkState) {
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
        self.seq.retain(|k| !keys.contains_key(k));
        let mut slots = Vec::new();
        for key in keys.keys() {
            if let Some(st) = self.marks.remove(key) {
                slots.push(st.slot);
                self.give_back(st);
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
        self.pick_epoch += u64::from(crossed);
        if any_dead {
            self.release_dead_slots();
            let end = self.seq.iter().map(|k| &self.marks[k]).filter(|st| st.at != UNPLACED).map(|st| st.at + st.cap).max().unwrap_or(0);
            self.order.truncate(end as usize);
            if self.seq.len() == self.present && self.clips.len() > self.live_clips {
                self.clips.truncate(self.live_clips);
                self.clips_dirty = true;
            }
            self.compact_if_bloated();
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
            self.pick_epoch += 1;
        }
        true
    }

    pub fn pick_epoch(&self) -> u64 {
        self.pick_epoch
    }

    pub fn transform(&self, key: Key) -> Option<Transform> {
        let idx = *self.slot_index.get(&key)?;
        self.slots[usize::from(idx)].as_ref().map(|s| s.base)
    }

    pub fn set_fraction(&mut self, fraction: f32) {
        if self.fraction != fraction {
            self.fraction = fraction;
            self.widget_dirty = true;
            self.pick_epoch += 1;
        }
    }

    pub fn set_opacity(&mut self, opacity: f32) {
        if self.opacity != opacity {
            self.opacity = opacity;
            self.widget_dirty = true;
        }
    }

    pub fn is_settled(&self) -> bool {
        self.moving.iter().all(|&i| {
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
        self.patch_into(&mut p);
        p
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

    pub fn pick(&self, point: Point) -> Option<Hit> {
        self.regions().find_map(|(h, clip)| self.posed(h, clip, point))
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
        self.regions().filter(|(h, _)| h.key == key).find_map(|(h, clip)| self.region_extent(h, clip))
    }

    pub fn hit_regions(&self) -> impl Iterator<Item = (Key, Option<Rect>)> + '_ {
        self.regions().map(|(h, clip)| (h.key, self.region_extent(h, clip)))
    }

    fn region_extent(&self, h: &BuiltHit, clip: Option<Rect>) -> Option<Rect> {
        if !self.takes_input(h.slot) {
            return None;
        }
        let t = self.slot_transform(h.slot);
        let rect = clipped(h.shape.extent(&t, self.fraction), clip);
        (!rect.is_empty() && clip.is_none_or(|c| h.shape.meets(&t, self.fraction, c))).then_some(rect)
    }

    pub fn regions_at(&self, point: Point) -> impl Iterator<Item = (usize, Key, Rect)> + '_ {
        self.regions().enumerate().filter_map(move |(i, (h, clip))| self.posed(h, clip, point).map(|hit| (i, hit.key, hit.rect)))
    }

    pub fn drawn_regions(&self, at: &[(f32, f32)]) -> Vec<Option<DrawnRegion>> {
        self.order
            .iter()
            .filter(|&&i| i != BLANK)
            .map(|&i| {
                let r = &self.pool[i as usize];
                let s = self.slot_record(usize::from(r.slot));
                let clip = self.clip_rect(r.clip);
                let (extent, mut points) = record_shape(r, &s, self.fraction, clip, at)?;
                for p in &mut points {
                    *p = p.filter(|&p| record_paints(r, &s, self.fraction, p));
                }
                let extent = clipped(extent, clip);
                (s.opacity > 0.0 && !extent.is_empty()).then_some(DrawnRegion { extent, points })
            })
            .collect()
    }

    pub fn painted_over(&self, drawn: usize, point: Point) -> bool {
        self.order.iter().filter(|&&i| i != BLANK).skip(drawn + 1).any(|&i| {
            let r = &self.pool[i as usize];
            let s = self.slot_record(usize::from(r.slot));
            s.opacity > 0.0 && self.clip_rect(r.clip).is_none_or(|c| c.contains(point)) && record_paints(r, &s, self.fraction, point)
        })
    }

    fn posed(&self, h: &BuiltHit, clip: Option<Rect>, point: Point) -> Option<Hit> {
        #[cfg(test)]
        crate::work::add(&crate::work::HIT_TESTS, 1);
        if !self.takes_input(h.slot) || clip.is_some_and(|c| !c.contains(point)) {
            return None;
        }
        let t = self.slot_transform(h.slot);
        if !h.shape.contains(&t, self.fraction, point) {
            return None;
        }
        let local = Point::new((point.x - t.translate.x) / t.scale.x, (point.y - t.translate.y) / t.scale.y);
        if !(local.x.is_finite() && local.y.is_finite()) {
            return None;
        }
        Some(Hit { key: h.key, rect: clipped(h.shape.extent(&t, self.fraction), clip), local })
    }

    pub fn owned_points(&self) -> Vec<(Point, Key)> {
        let mut owners: std::collections::HashMap<u32, (Owner, Option<Rect>)> = std::collections::HashMap::new();
        for st in self.marks.values() {
            if let Some(o) = st.owner {
                owners.extend(st.pool.iter().map(|&i| (i, (o, st.laid))));
            }
        }
        let drawn: Vec<(Record, Owner, Option<Rect>)> = self.order.iter().filter_map(|i| owners.get(i).map(|&(o, laid)| (self.pool[*i as usize], o, laid))).collect();
        let takes = |r: &Record, p: Point| self.takes_input(r.slot) && self.clip_rect(r.clip).is_none_or(|c| c.contains(p));
        let mut out = Vec::new();
        for (i, (r, o, laid)) in drawn.iter().enumerate() {
            let t = self.slot_transform(r.slot);
            for p in crate::pick::samples(r, &t, self.fraction, *laid) {
                if !takes(r, p) || !crate::pick::holds(r, &t, self.fraction, *laid, crate::Reach::EXACT, p) {
                    continue;
                }
                let covered = drawn[i + 1..].iter().any(|(q, k, ql)| k.key != o.key && takes(q, p) && crate::pick::holds(q, &self.slot_transform(q.slot), self.fraction, *ql, k.reach, p));
                if !covered {
                    out.push((p, o.key));
                }
            }
        }
        out
    }

    pub fn hit_keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.items.iter().flat_map(|it| it.hits.iter().map(|h| h.key)).chain(self.fading.iter().map(|f| f.hit.key))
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
                Node { bounds, parent: resolved.parents[i].map(NodeId::listed), hour: resolved.hours[i], ..n.node.clone() }
            })
            .collect()
    }

    pub fn draw_list(&self) -> Vec<(Record, SlotRecord)> {
        self.order.iter().filter(|&&i| i != BLANK).map(|&i| {
            let r = self.pool[i as usize];
            (r, self.slot_record(usize::from(r.slot)))
        }).collect()
    }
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

fn lerp(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

fn angles_at(angles: Tween<(f32, f32)>, f: f32) -> (f32, f32) {
    (lerp(angles.from.0, angles.to.0, f), lerp(angles.from.1, angles.to.1, f))
}

impl HitShape {
    fn contains(&self, t: &Transform, f: f32, p: Point) -> bool {
        match *self {
            HitShape::Rect(r) => transform_rect(t, rect_at(r, f)).contains(p),
            HitShape::Band(band) => band.posed(t, f).contains(p, f),
            HitShape::Mark { record, laid, reach } => crate::pick::holds(&record, t, f, laid, reach, p),
            HitShape::Sector { centre, radii, angles } => {
                let (a0, a1) = angles_at(angles, f);
                let span = (a1 - a0).abs();
                let c = t.apply(centre);
                let (dx, dy) = (p.x - c.x, p.y - c.y);
                let r = dx.hypot(dy);
                let lo = a0.min(a1).rem_euclid(std::f32::consts::TAU);
                span > 0.0 && r >= radii.0 && r < radii.1 && (span >= std::f32::consts::TAU || (dy.atan2(dx) - lo).rem_euclid(std::f32::consts::TAU) < span)
            }
        }
    }

    fn extent(&self, t: &Transform, f: f32) -> Rect {
        match *self {
            HitShape::Rect(r) => transform_rect(t, rect_at(r, f)),
            HitShape::Band(band) => {
                let posed = band.posed(t, f);
                let (y0, y1) = posed.edges.from.span();
                Rect::new(posed.x.0.min(posed.x.1), y0, posed.x.0.max(posed.x.1), y1)
            }
            HitShape::Sector { centre, radii, angles } => {
                let (a0, a1) = angles_at(angles, f);
                arc_extent(t.apply(centre), radii, a0.min(a1), a0.max(a1))
            }
            HitShape::Mark { record, laid, .. } => crate::pick::extent(&record, t, f, laid).unwrap_or_default(),
        }
    }

    fn meets(&self, t: &Transform, f: f32, clip: Rect) -> bool {
        match *self {
            HitShape::Rect(r) => !clipped(transform_rect(t, rect_at(r, f)), Some(clip)).is_empty(),
            HitShape::Band(band) => band_meets(&band.posed(t, f), clip),
            HitShape::Sector { centre, radii, angles } => {
                let (a0, a1) = angles_at(angles, f);
                sector_meets(t.apply(centre), radii, a0.min(a1), (a1 - a0).abs(), clip)
            }
            HitShape::Mark { .. } => !clipped(self.extent(t, f), Some(clip)).is_empty(),
        }
    }
}

fn band_meets(band: &BandHit, clip: Rect) -> bool {
    let (bx0, bx1) = (band.x.0.min(band.x.1), band.x.0.max(band.x.1));
    let (ox0, ox1) = (bx0.max(clip.x0), bx1.min(clip.x1));
    if !(ox0 < ox1) {
        return false;
    }
    let ease = |x: f32| crate::builder::band_ease((x - band.x.0) / (band.x.1 - band.x.0), band.curvature).0;
    let (ea, eb) = (ease(ox0), ease(ox1));
    let e = band.edges.from;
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
    if near.x.hypot(near.y) > r1 || far.x.hypot(far.y) < r0 {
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

#[derive(Clone, PartialEq, Debug)]
pub struct DrawnRegion {
    pub extent: Rect,
    pub points: Vec<Option<Point>>,
}

fn record_shape(r: &Record, s: &SlotRecord, fraction: f32, clip: Option<Rect>, at: &[(f32, f32)]) -> Option<(Rect, Vec<Option<Point>>)> {
    use crate::record::{flag, kind};
    let a: [f32; 4] = if r.flags & flag::TWO_STATE != 0 { std::array::from_fn(|i| lerp(r.f[i], r.a[i], fraction)) } else { r.a };
    let xf = |x: f32, y: f32| Point::new(x * s.scale[0] + s.translate[0], y * s.scale[1] + s.translate[1]);
    let span = |p: Point, q: Point| Rect::new(p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y));
    let lo = a.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = a.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let (extent, place): (Rect, &dyn Fn(f32, f32) -> Point) = match r.kind {
        kind::RECT | kind::ART | kind::HATCH | kind::GLASS => {
            let shown = clipped(span(xf(a[0], a[1]), xf(a[2], a[3])), clip);
            return Some((shown, at.iter().map(|&(u, v)| (!shown.is_empty()).then(|| Point::new(lerp(shown.x0, shown.x1, u), lerp(shown.y0, shown.y1, v)))).collect()));
        }
        kind::CAPSULE => (span(xf(a[0], a[1]), xf(a[2], a[3])).inset(-r.b[0]), &|u, _| xf(lerp(a[0], a[2], u), lerp(a[1], a[3], u))),
        kind::TRAPEZOID => (span(xf(a[0], a[2].min(a[3]).min(r.b[0])), xf(a[1], a[2].max(a[3]).max(r.b[0]))), &|u, v| xf(lerp(a[0], a[1], u), lerp(lerp(a[2], a[3], u), r.b[0], v))),
        kind::BAND => (span(xf(r.b[0], lo), xf(r.b[1], hi)), &|u, v| {
            let e = crate::builder::band_ease(u, r.b[2]).0;
            xf(lerp(r.b[0], r.b[1], u), lerp(lerp(a[0], a[2], e), lerp(a[1], a[3], e), v))
        }),
        kind::SECTOR => (arc_extent(xf(r.b[0], r.b[1]), (a[0], a[1]), a[2].min(a[3]), a[2].max(a[3])), &|u, v| {
            let c = xf(r.b[0], r.b[1]);
            let (angle, radius) = (lerp(a[2].min(a[3]), a[2].max(a[3]), u), lerp(a[0], a[1], v));
            Point::new(c.x + radius * angle.cos(), c.y + radius * angle.sin())
        }),
        _ => return None,
    };
    Some((extent, at.iter().map(|&(u, v)| Some(place(u, v)).filter(|p| clip.is_none_or(|c| c.contains(*p)))).collect()))
}

fn record_paints(r: &Record, s: &SlotRecord, fraction: f32, p: Point) -> bool {
    use crate::record::{flag, kind};
    let a: [f32; 4] = if r.flags & flag::TWO_STATE != 0 { std::array::from_fn(|i| lerp(r.f[i], r.a[i], fraction)) } else { r.a };
    let xf = |x: f32, y: f32| Point::new(x * s.scale[0] + s.translate[0], y * s.scale[1] + s.translate[1]);
    let between = |v: f32, e0: f32, e1: f32| v >= e0.min(e1) && v < e0.max(e1);
    let local = Point::new((p.x - s.translate[0]) / s.scale[0], (p.y - s.translate[1]) / s.scale[1]);
    match r.kind {
        kind::RECT | kind::ART | kind::HATCH | kind::GLASS => {
            let (q0, q1) = (xf(a[0], a[1]), xf(a[2], a[3]));
            between(p.x, q0.x, q1.x) && between(p.y, q0.y, q1.y)
        }
        kind::CAPSULE => {
            let (q0, q1) = (xf(a[0], a[1]), xf(a[2], a[3]));
            let (dx, dy) = (q1.x - q0.x, q1.y - q0.y);
            let len = dx * dx + dy * dy;
            let t = if len > 0.0 { (((p.x - q0.x) * dx + (p.y - q0.y) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
            (p.x - q0.x - t * dx).hypot(p.y - q0.y - t * dy) <= r.b[0]
        }
        kind::TRAPEZOID => {
            let u = (local.x - a[0]) / (a[1] - a[0]);
            between(local.x, a[0], a[1]) && between(local.y, lerp(a[2], a[3], u), r.b[0])
        }
        kind::BAND => {
            let u = (local.x - r.b[0]) / (r.b[1] - r.b[0]);
            let e = crate::builder::band_ease(u, r.b[2]).0;
            between(local.x, r.b[0], r.b[1]) && between(local.y, lerp(a[0], a[2], e), lerp(a[1], a[3], e))
        }
        kind::SECTOR => {
            let c = xf(r.b[0], r.b[1]);
            let (dx, dy) = (p.x - c.x, p.y - c.y);
            let (lo, span) = (a[2].min(a[3]), (a[3] - a[2]).abs());
            let radius = dx.hypot(dy);
            span > 0.0 && radius >= a[0] && radius < a[1] && (span >= std::f32::consts::TAU || (dy.atan2(dx) - lo.rem_euclid(std::f32::consts::TAU)).rem_euclid(std::f32::consts::TAU) < span)
        }
        _ => false,
    }
}

fn rect_at(r: Tween<Rect>, f: f32) -> Rect {
    Rect::new(lerp(r.from.x0, r.to.x0, f), lerp(r.from.y0, r.to.y0, f), lerp(r.from.x1, r.to.x1, f), lerp(r.from.y1, r.to.y1, f))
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

    pub fn draw_list(&self) -> Vec<(Record, SlotRecord)> {
        self.order
            .iter()
            .filter(|&&i| i != BLANK)
            .map(|&i| {
                let r = self.pool[i as usize];
                (r, self.slots.get(usize::from(r.slot)).copied().unwrap_or(SlotRecord::IDENTITY))
            })
            .collect()
    }
}
