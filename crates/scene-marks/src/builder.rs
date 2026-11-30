use std::sync::atomic::{AtomicU64, Ordering};

use crate::key::KeyMap;
use crate::record::{flag, kind, Record};
use crate::semantics::{Node, NodeId};
use crate::text::ShapedText;
use crate::{Color, Key, Point, Rect, Transform, Tween};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SlotId(pub(crate) u32);

impl SlotId {
    pub const NONE: SlotId = SlotId(0);
    const REFUSED: SlotId = SlotId(u32::MAX);
}

pub(crate) const SLOT_LIMIT: usize = u16::MAX as usize;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ClipId(pub(crate) u16);

impl ClipId {
    pub const WIDGET: ClipId = ClipId(0);
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ArtId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct RampId(pub u8);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Corners(u8);

impl Corners {
    pub const ROUND: Corners = Corners(0);
    pub const SQUARE: Corners = Corners(
        flag::SQUARE_TOP_LEFT | flag::SQUARE_TOP_RIGHT | flag::SQUARE_BOTTOM_RIGHT | flag::SQUARE_BOTTOM_LEFT,
    );
    pub const ROUND_RIGHT: Corners = Corners(flag::SQUARE_TOP_LEFT | flag::SQUARE_BOTTOM_LEFT);
    pub const ROUND_LEFT: Corners = Corners(flag::SQUARE_TOP_RIGHT | flag::SQUARE_BOTTOM_RIGHT);
    pub const ROUND_TOP: Corners = Corners(flag::SQUARE_BOTTOM_LEFT | flag::SQUARE_BOTTOM_RIGHT);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Paint {
    Solid(Color),
    Gradient { from: Color, to: Color, horizontal: bool },
    Ramp { ramp: RampId, t: Tween<f32>, alpha: f32 },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stroke {
    pub width: f32,
    pub color: Color,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RectStyle {
    pub fill: Paint,
    pub stroke: Option<Stroke>,
    pub radius: f32,
    pub corners: Corners,
}

impl RectStyle {
    pub fn fill(color: Color) -> Self {
        Self { fill: Paint::Solid(color), stroke: None, radius: 0.0, corners: Corners::ROUND }
    }

    pub fn paint(fill: Paint) -> Self {
        Self { fill, stroke: None, radius: 0.0, corners: Corners::ROUND }
    }

    pub fn radius(self, radius: f32) -> Self {
        Self { radius, ..self }
    }

    pub fn corners(self, corners: Corners) -> Self {
        Self { corners, ..self }
    }

    pub fn stroke(self, width: f32, color: Color) -> Self {
        Self { stroke: Some(Stroke { width, color }), ..self }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub x0: f32,
    pub x1: f32,
    pub top0: f32,
    pub top1: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AreaPaint {
    Solid(Color),
    Gradient { top: Color, bottom: Color, y_top: f32, y_bottom: f32 },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hatch {
    pub pitch: f32,
    pub width: f32,
    pub radius: f32,
    pub line: Color,
    pub ground: Color,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GlassSource {
    Backdrop,
    Live,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Glass {
    pub tint: Color,
    pub flat_tint: Color,
    pub highlight: Color,
    pub edge: Color,
    pub edge_width: f32,
    pub source: GlassSource,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Stamp(u64);

impl Stamp {
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Stamp(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltMark {
    pub key: Key,
    pub slot: u16,
    pub text: bool,
    pub dropped: bool,
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltHit {
    pub key: Key,
    pub slot: u16,
    pub clip: u16,
    pub rect: Rect,
}

#[derive(Clone, Debug)]
pub(crate) struct BuiltNode {
    pub node: Node,
    pub slot: u16,
    pub clip: u16,
    pub parent: Option<Key>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltItem {
    pub group: Option<(Key, Stamp)>,
    pub kept: bool,
    pub marks: u32,
    pub hits: u32,
    pub nodes: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Build {
    pub(crate) marks: Vec<BuiltMark>,
    pub(crate) records: Vec<Record>,
    pub(crate) slots: Vec<(Key, Transform)>,
    pub(crate) clips: Vec<Rect>,
    pub(crate) hits: Vec<BuiltHit>,
    pub(crate) nodes: Vec<BuiltNode>,
    pub(crate) items: Vec<BuiltItem>,
    pub(crate) faults: usize,
    pub(crate) spoiled: Vec<Key>,
}

pub(crate) struct ItemRanges {
    pub marks: std::ops::Range<usize>,
    pub hits: std::ops::Range<usize>,
    pub nodes: std::ops::Range<usize>,
}

pub(crate) fn ranges(items: &[BuiltItem], ends: (usize, usize, usize), i: usize) -> ItemRanges {
    let a = items[i];
    let (m, h, n) = match items.get(i + 1) {
        Some(b) => (b.marks as usize, b.hits as usize, b.nodes as usize),
        None => ends,
    };
    ItemRanges { marks: a.marks as usize..m, hits: a.hits as usize..h, nodes: a.nodes as usize..n }
}

impl Build {
    pub fn mark_count(&self) -> usize {
        self.marks.len()
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    pub fn kept_groups(&self) -> usize {
        self.items.iter().filter(|i| i.kept).count()
    }

    pub fn faults(&self) -> usize {
        self.faults
    }

    pub(crate) fn ends(&self) -> (usize, usize, usize) {
        (self.marks.len(), self.hits.len(), self.nodes.len())
    }

    fn clear(&mut self) {
        self.marks.clear();
        self.records.clear();
        self.slots.clear();
        self.clips.clear();
        self.hits.clear();
        self.nodes.clear();
        self.items.clear();
        self.faults = 0;
        self.spoiled.clear();
    }
}

#[derive(Clone, Copy, Default)]
struct Foreign {
    slot: bool,
    clip: bool,
    parent: bool,
}

impl Open {
    fn owns_parent(&self, node: u32) -> bool {
        Some(node) == self.parent || node >= self.nodes
    }
}

fn clip_bits(rect: Rect) -> [u32; 4] {
    rect.to_array().map(|v| (v + 0.0).to_bits())
}

#[derive(Clone, Copy)]
struct Join {
    key: Key,
    slot: Option<u16>,
}

fn clip_key(rect: Rect) -> Key {
    Key::of(rect.to_array().map(|v| (v + 0.0).to_bits()))
}

#[derive(Clone, Copy, PartialEq)]
struct Context {
    slot: Option<Key>,
    clip: Option<[u32; 4]>,
    parent: Option<Key>,
    refused: bool,
}

#[derive(Clone, Copy)]
struct Committed {
    stamp: Stamp,
    context: Context,
    clips: (u16, u16),
    slots: (u32, u32),
    keepable: bool,
}

#[derive(Clone, Copy)]
struct Open {
    key: Key,
    stamp: Stamp,
    body: u32,
    slot: u16,
    refused: bool,
    clip: u16,
    parent: Option<u32>,
    context: Context,
    clips: u16,
    slots: u32,
    nodes: u32,
    faults: usize,
}

#[derive(Default)]
pub struct SceneBuilder {
    build: Build,
    slot_keys: KeyMap<u16>,
    clip_index: KeyMap<u16>,
    mark_keys: KeyMap<()>,
    skipping: bool,
    slot: u16,
    refused: bool,
    clip: u16,
    parent: Option<u32>,
    foreign: Foreign,
    bodies: u32,
    slot_body: Vec<u32>,
    clip_body: Vec<u32>,
    open: Option<Open>,
    loose: bool,
    join: Option<Join>,
    off_slot: bool,
    committed: KeyMap<Committed>,
    pending: KeyMap<Committed>,
    committed_clips: Vec<Rect>,
    declared: Vec<(Key, Transform)>,
    committed_declared: Vec<(Key, Transform)>,
    verified: usize,
    broken: bool,
}

impl SceneBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn slot(&mut self, key: Key, transform: Transform) -> SlotId {
        if self.open.is_some() {
            self.declared.push((key, transform));
        }
        self.declare(key, transform)
    }

    fn declare(&mut self, key: Key, transform: Transform) -> SlotId {
        let body = self.open.map_or(0, |o| o.body);
        if let Some(&id) = self.slot_keys.get(&key) {
            self.build.slots[usize::from(id) - 1].1 = transform;
            self.slot_body[usize::from(id) - 1] = body;
            return SlotId(u32::from(id));
        }
        if self.build.slots.len() == SLOT_LIMIT {
            self.build.faults += 1;
            return SlotId::REFUSED;
        }
        self.build.slots.push((key, transform));
        self.slot_body.push(body);
        let id = self.build.slots.len() as u16;
        self.slot_keys.insert(key, id);
        SlotId(u32::from(id))
    }

    pub fn clip(&mut self, rect: Rect) -> ClipId {
        let key = clip_key(rect);
        let body = self.open.map_or(0, |o| o.body);
        if let Some(&id) = self.clip_index.get(&key) {
            #[cfg(test)]
            crate::work::add(&crate::work::CLIP_COMPARES, 1);
            if self.build.clips[usize::from(id) - 1] == rect {
                self.clip_body[usize::from(id) - 1] = body;
                return ClipId(id);
            }
        }
        self.build.clips.push(rect);
        self.clip_body.push(body);
        let id = u16::try_from(self.build.clips.len()).expect("more than 65535 clips in one widget");
        self.clip_index.insert(key, id);
        ClipId(id)
    }

    pub fn set_slot(&mut self, slot: SlotId) {
        self.refused = slot == SlotId::REFUSED;
        self.slot = if self.refused { 0 } else { slot.0 as u16 };
        self.foreign.slot = self.open.is_some_and(|o| {
            let own = self.slot == 0 || self.slot == o.slot || self.slot_body[usize::from(self.slot) - 1] == o.body;
            !own || (self.refused && !o.refused)
        });
    }

    pub fn set_clip(&mut self, clip: ClipId) {
        self.clip = clip.0;
        self.foreign.clip = self.open.is_some_and(|o| self.clip != 0 && self.clip != o.clip && self.clip_body[usize::from(self.clip) - 1] != o.body);
    }

    pub fn set_parent(&mut self, parent: Option<NodeId>) {
        self.parent = parent.map(|p| p.0).filter(|&p| (p as usize) < self.build.nodes.len());
        self.foreign.parent = self.open.is_some_and(|o| self.parent.is_some_and(|p| !o.owns_parent(p)));
    }

    fn replay_fits(&self, c: &Committed) -> bool {
        self.build.slots.len() + (c.slots.1 - c.slots.0) as usize <= SLOT_LIMIT
    }

    fn context(&self) -> Context {
        let slot = usize::from(self.slot).checked_sub(1).map(|i| self.build.slots[i].0);
        let clip = usize::from(self.clip).checked_sub(1).map(|i| clip_bits(self.build.clips[i]));
        let parent = self.parent.map(|p| self.build.nodes[p as usize].node.key);
        Context { slot, clip, parent, refused: self.refused }
    }

    fn prefix_holds(&mut self, clips: usize) -> bool {
        while !self.broken && self.verified < clips {
            #[cfg(test)]
            crate::work::add(&crate::work::CLIP_COMPARES, 1);
            if self.committed_clips.get(self.verified) == Some(&self.build.clips[self.verified]) {
                self.verified += 1;
            } else {
                self.broken = true;
            }
        }
        !self.broken
    }

    pub fn group(&mut self, key: Key, stamp: Stamp) -> bool {
        assert!(self.open.is_none(), "scene groups do not nest");
        assert!(self.join.is_none(), "a joined mark does not cross a group boundary");
        self.loose = false;
        if self.pending.contains_key(&key) {
            self.build.faults += 1;
            return true;
        }
        let clips = self.build.clips.len();
        let context = self.context();
        let kept = match self.committed.get(&key).copied() {
            Some(c) if c.keepable && c.stamp == stamp && c.context == context && clips == usize::from(c.clips.0) && self.replay_fits(&c) && self.prefix_holds(clips) => Some(c),
            _ => None,
        };
        let b = &mut self.build;
        b.items.push(BuiltItem {
            group: Some((key, stamp)),
            kept: kept.is_some(),
            marks: b.marks.len() as u32,
            hits: b.hits.len() as u32,
            nodes: b.nodes.len() as u32,
        });
        match kept {
            Some(c) => {
                for (i, rect) in self.committed_clips[clips..usize::from(c.clips.1)].iter().enumerate() {
                    b.clips.push(*rect);
                    self.clip_body.push(0);
                    self.clip_index.insert(clip_key(*rect), (clips + i + 1) as u16);
                }
                let start = self.declared.len() as u32;
                for i in c.slots.0..c.slots.1 {
                    let (k, t) = self.committed_declared[i as usize];
                    self.declared.push((k, t));
                    self.declare(k, t);
                }
                let slots = (start, self.declared.len() as u32);
                self.pending.insert(key, Committed { slots, ..c });
                true
            }
            None => {
                let slots = self.declared.len() as u32;
                let faults = self.build.faults;
                self.bodies += 1;
                let nodes = self.build.nodes.len() as u32;
                self.open = Some(Open { key, stamp, body: self.bodies, slot: self.slot, refused: self.refused, clip: self.clip, parent: self.parent, context, clips: clips as u16, slots, nodes, faults });
                false
            }
        }
    }

    pub fn end_group(&mut self) {
        assert!(self.join.is_none(), "a joined mark does not cross a group boundary");
        let open = self.open.take().expect("end_group without an open group");
        self.slot = open.slot;
        self.refused = open.refused;
        self.clip = open.clip;
        self.parent = open.parent;
        self.foreign = Foreign::default();
        let end = u16::try_from(self.build.clips.len()).expect("more than 65535 clips in one widget");
        let record = Committed {
            stamp: open.stamp,
            context: open.context,
            clips: (open.clips, end),
            slots: (open.slots, self.declared.len() as u32),
            keepable: self.build.faults == open.faults,
        };
        self.pending.insert(open.key, record);
    }

    pub fn join(&mut self, key: Key) {
        assert!(self.join.is_none(), "joined marks do not nest");
        self.join = Some(Join { key, slot: None });
    }

    pub fn end_join(&mut self) {
        self.join = None;
        self.off_slot = false;
    }

    pub fn forget(&mut self) {
        self.committed.clear();
        self.committed_clips.clear();
        self.committed_declared.clear();
    }

    pub fn clear(&mut self) {
        self.build.clear();
        self.slot_keys.clear();
        self.clip_index.clear();
        self.mark_keys.clear();
        self.pending.clear();
        self.declared.clear();
        self.slot_body.clear();
        self.clip_body.clear();
        self.slot = 0;
        self.refused = false;
        self.clip = 0;
        self.parent = None;
        self.foreign = Foreign::default();
        self.bodies = 0;
        self.open = None;
        self.loose = false;
        self.skipping = false;
        self.join = None;
        self.off_slot = false;
        self.verified = 0;
        self.broken = false;
    }

    pub(crate) fn build_mut(&mut self) -> &mut Build {
        assert!(self.open.is_none(), "a scene group is still open");
        assert!(self.join.is_none(), "a joined mark is still open");
        &mut self.build
    }

    pub(crate) fn commit(&mut self) {
        for key in &self.build.spoiled {
            if let Some(c) = self.pending.get_mut(key) {
                c.keepable = false;
            }
        }
        std::mem::swap(&mut self.committed, &mut self.pending);
        self.committed_clips.clear();
        self.committed_clips.extend_from_slice(&self.build.clips);
        std::mem::swap(&mut self.committed_declared, &mut self.declared);
        self.clear();
    }

    fn item(&mut self) {
        if self.open.is_none() && !self.loose {
            self.loose = true;
            let b = &mut self.build;
            b.items.push(BuiltItem { group: None, kept: false, marks: b.marks.len() as u32, hits: b.hits.len() as u32, nodes: b.nodes.len() as u32 });
        }
    }

    fn begin(&mut self, key: Key) {
        self.begin_mark(key, false);
    }

    fn outside(&mut self) -> bool {
        let foreign = self.foreign.slot || self.foreign.clip;
        if foreign {
            self.build.faults += 1;
        }
        foreign
    }

    fn begin_mark(&mut self, key: Key, text: bool) {
        let (key, text) = match self.join {
            Some(Join { slot: Some(slot), .. }) => {
                self.off_slot = slot != self.slot || self.foreign.clip;
                if self.off_slot && !self.skipping {
                    self.build.faults += 1;
                }
                return;
            }
            Some(Join { key: joined, slot: None }) => {
                self.join = Some(Join { key: joined, slot: Some(self.slot) });
                (joined, true)
            }
            None => (key, text),
        };
        self.item();
        if self.outside() || self.refused {
            self.skipping = true;
            return;
        }
        self.skipping = self.mark_keys.insert(key, ()).is_some();
        if self.skipping {
            self.build.faults += 1;
            return;
        }
        self.build.marks.push(BuiltMark { key, slot: self.slot, text, dropped: false, start: self.build.records.len() as u32, len: 0 });
    }

    fn push(&mut self, mut r: Record) {
        if self.skipping || self.off_slot || self.refused {
            return;
        }
        r.slot = self.slot;
        r.clip = self.clip;
        self.build.records.push(r);
        if let Some(m) = self.build.marks.last_mut() {
            m.len += 1;
        }
    }

    fn two(a: [f32; 4], f: [f32; 4]) -> ([f32; 4], [f32; 4], u8) {
        if a == f { (a, [0.0; 4], 0) } else { (a, f, flag::TWO_STATE) }
    }

    pub fn rect(&mut self, key: Key, rect: impl Into<Tween<Rect>>, style: &RectStyle) {
        let t = rect.into();
        self.begin(key);
        let (a, f, two) = Self::two(t.to.to_array(), t.from.to_array());
        let stroke = style.stroke.unwrap_or(Stroke { width: 0.0, color: Color::TRANSPARENT });
        let mut r = Record { a, f, kind: kind::RECT, flags: two | style.corners.0, ..Record::default() };
        r.b = [style.radius, stroke.width, 0.0, 0.0];
        match style.fill {
            Paint::Solid(c) => {
                r.color = c.0;
                r.color2 = stroke.color.0;
            }
            Paint::Gradient { from, to, horizontal } => {
                debug_assert!(style.stroke.is_none(), "a gradient rect has no stroke");
                r.color = from.0;
                r.color2 = to.0;
                r.b[1] = 0.0;
                r.flags |= flag::GRADIENT | if horizontal { flag::GRADIENT_HORIZONTAL } else { 0 };
            }
            Paint::Ramp { ramp, t, alpha } => {
                r.color = u32::from(ramp.0) | (((alpha.clamp(0.0, 1.0) * 255.0).round() as u32) << 24);
                r.color2 = stroke.color.0;
                r.b[2] = t.from;
                r.b[3] = t.to;
                r.flags |= flag::RAMP;
            }
        }
        self.push(r);
    }

    pub fn text(&mut self, key: Key, origin: impl Into<Tween<Point>>, text: &ShapedText, color: Color) {
        let o = origin.into();
        self.begin_mark(key, true);
        for g in &text.glyphs {
            let (dx, dy) = (g.x as f32, g.y as f32);
            let (a, f, two) = Self::two([o.to.x, o.to.y, dx, dy], [o.from.x, o.from.y, dx, dy]);
            self.push(Record { a, f, kind: kind::GLYPH, flags: two, color: color.0, color2: g.id.0, ..Record::default() });
        }
    }

    pub fn art(&mut self, key: Key, rect: Rect, art: ArtId, radius: f32, tint: Color) {
        self.begin(key);
        self.push(Record {
            a: rect.to_array(),
            b: [radius, 0.0, 0.0, 0.0],
            kind: kind::ART,
            color: tint.0,
            color2: art.0,
            ..Record::default()
        });
    }

    pub fn line(&mut self, key: Key, ends: impl Into<Tween<(Point, Point)>>, width: f32, color: Color) {
        let t = ends.into();
        self.begin(key);
        let (a, f, two) =
            Self::two([t.to.0.x, t.to.0.y, t.to.1.x, t.to.1.y], [t.from.0.x, t.from.0.y, t.from.1.x, t.from.1.y]);
        self.push(Record { a, f, b: [width * 0.5, 0.0, 0.0, 0.0], kind: kind::CAPSULE, flags: two, color: color.0, ..Record::default() });
    }

    pub fn area(&mut self, key: Key, area: impl Into<Tween<Area>>, paint: &AreaPaint) {
        self.trapezoid(key, area.into(), paint, 0);
    }

    pub fn tiled_area(&mut self, key: Key, area: impl Into<Tween<Area>>, paint: &AreaPaint) {
        self.trapezoid(key, area.into(), paint, flag::TILED);
    }

    fn trapezoid(&mut self, key: Key, t: Tween<Area>, paint: &AreaPaint, extra: u8) {
        assert!(t.from.bottom == t.to.bottom, "an area tween has a fixed baseline: tween its tops, not its bottom");
        self.begin(key);
        let arr = |a: Area| [a.x0, a.x1, a.top0, a.top1];
        let (a, f, two) = Self::two(arr(t.to), arr(t.from));
        let mut r = Record { a, f, kind: kind::TRAPEZOID, flags: two | extra, ..Record::default() };
        match *paint {
            AreaPaint::Solid(c) => {
                r.color = c.0;
                r.b = [t.to.bottom, 0.0, 0.0, 0.0];
            }
            AreaPaint::Gradient { top, bottom, y_top, y_bottom } => {
                r.color = top.0;
                r.color2 = bottom.0;
                r.flags |= flag::GRADIENT;
                r.b = [t.to.bottom, y_top, y_bottom, 0.0];
            }
        }
        self.push(r);
    }

    pub fn sector(&mut self, key: Key, center: Point, radii: (f32, f32), angles: impl Into<Tween<(f32, f32)>>, gap: f32, color: Color) {
        let t = angles.into();
        self.begin(key);
        let (a, f, two) = Self::two([radii.0, radii.1, t.to.0, t.to.1], [radii.0, radii.1, t.from.0, t.from.1]);
        self.push(Record { a, f, b: [center.x, center.y, gap, 0.0], kind: kind::SECTOR, flags: two, color: color.0, ..Record::default() });
    }

    pub fn hatch(&mut self, key: Key, rect: impl Into<Tween<Rect>>, hatch: &Hatch) {
        let t = rect.into();
        self.begin(key);
        let (a, f, two) = Self::two(t.to.to_array(), t.from.to_array());
        self.push(Record {
            a,
            f,
            flags: two,
            b: [hatch.pitch, hatch.width, hatch.radius, 0.0],
            kind: kind::HATCH,
            color: hatch.line.0,
            color2: hatch.ground.0,
            ..Record::default()
        });
    }

    pub fn shadow(&mut self, key: Key, caster: Rect, radius: f32, shadow: &Shadow) {
        self.begin(key);
        let s = caster.translate(shadow.dx, shadow.dy).inset(-shadow.spread);
        self.push(Record {
            a: s.to_array(),
            f: caster.to_array(),
            b: [(radius + shadow.spread).max(0.0), shadow.blur * 0.5, radius, 0.0],
            kind: kind::SHADOW,
            color: shadow.color.0,
            ..Record::default()
        });
    }

    pub fn glass(&mut self, key: Key, rect: Rect, radius: f32, glass: &Glass) {
        self.begin(key);
        let source = match glass.source {
            GlassSource::Backdrop => 0.0,
            GlassSource::Live => 1.0,
        };
        self.push(Record {
            a: rect.to_array(),
            f: [f32::from_bits(glass.highlight.0), f32::from_bits(glass.edge.0), source, 0.0],
            b: [radius, glass.edge_width, 0.0, 0.0],
            kind: kind::GLASS,
            color: glass.tint.0,
            color2: glass.flat_tint.0,
            ..Record::default()
        });
    }

    pub fn hit(&mut self, key: Key, rect: Rect) {
        self.item();
        if self.outside() || self.refused {
            return;
        }
        self.build.hits.push(BuiltHit { key, slot: self.slot, clip: self.clip, rect });
    }

    pub fn node(&mut self, node: Node) -> NodeId {
        let index = node.parent.map(|p| p.0).filter(|&p| (p as usize) < self.build.nodes.len()).or(self.parent);
        let foreign = match (node.parent, self.open) {
            (Some(_), Some(o)) => index.is_some_and(|p| !o.owns_parent(p)),
            _ => self.foreign.parent,
        };
        let parent = index.map(|p| self.build.nodes[p as usize].node.key);
        self.push_node(node, parent, foreign)
    }

    pub fn node_in(&mut self, node: Node, parent: Key) -> NodeId {
        self.push_node(node, Some(parent), false)
    }

    fn push_node(&mut self, node: Node, parent: Option<Key>, foreign_parent: bool) -> NodeId {
        self.item();
        if foreign_parent && self.open.is_some() {
            self.build.faults += 1;
            return NodeId(u32::MAX);
        }
        if self.outside() || self.refused {
            return NodeId(u32::MAX);
        }
        self.build.nodes.push(BuiltNode { node: Node { parent: None, ..node }, slot: self.slot, clip: self.clip, parent });
        NodeId(self.build.nodes.len() as u32 - 1)
    }

    pub fn finish(self) -> Build {
        assert!(self.open.is_none(), "a scene group is still open");
        assert!(self.join.is_none(), "a joined mark is still open");
        self.build
    }
}
