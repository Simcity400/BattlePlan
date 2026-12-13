use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::fault::{Fault, FaultKind};
use crate::pick::Reach;
use crate::key::{KeyMap, StableHasher};
use crate::record::{flag, kind, Record};
use crate::semantics::{Node, NodeId};
use crate::text::ShapedText;
use crate::{Color, Key, Point, Rect, Transform, Tween};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SlotId {
    pub(crate) id: u32,
    epoch: u32,
}

impl SlotId {
    pub const NONE: SlotId = SlotId { id: 0, epoch: 0 };
}

pub(crate) const SLOT_LIMIT: usize = u16::MAX as usize;
pub(crate) const CLIP_LIMIT: usize = u16::MAX as usize;
const REFUSED: u32 = 1 << 31;
const NO_NODE: u32 = u32::MAX;
const RAW_SLOT: u8 = 1;
const RAW_CLIP: u8 = 2;
const RAW_PARENT: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ClipId {
    pub(crate) id: u32,
    epoch: u32,
}

impl ClipId {
    pub const WIDGET: ClipId = ClipId { id: 0, epoch: 0 };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupEnd {
    Built,
    Dropped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    None,
    Live(usize),
    Refused(usize),
    Stale,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeUse {
    Absent,
    Live(usize),
    Alias(Key),
    Stale,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ArtId(pub u32);

pub type ArtSize = [u32; 2];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct RampId(pub u8);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct LensId(pub u8);

impl LensId {
    pub const fn face(role: scene_style::LensFaceRole) -> Self {
        LensId(role as u8)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Through {
    pub saturation: f32,
    pub gain: f32,
    pub wash: [f32; 3],
}

impl Through {
    pub const fn frosted(saturation: f32, brightness: f32) -> Self {
        Self { saturation, gain: brightness, wash: [0.0; 3] }
    }

    pub fn then(self, saturation: f32, brightness: f32, fill: Color) -> Self {
        let a = f32::from(fill.a()) / 255.0;
        let luma = 0.2126 * self.wash[0] + 0.7152 * self.wash[1] + 0.0722 * self.wash[2];
        let top = [fill.r(), fill.g(), fill.b()].map(|v| f32::from(v) / 255.0);
        let wash = std::array::from_fn(|i| top[i] * a + (1.0 - a) * brightness * (luma + (self.wash[i] - luma) * saturation));
        Self { saturation: self.saturation * saturation, gain: (1.0 - a) * brightness * self.gain, wash }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LensGlass {
    pub lens: LensId,
    pub flat_tint: Color,
    pub frost: f32,
    pub through: Through,
    pub refracts: bool,
    pub lift: f32,
    pub fade: f32,
    pub source: GlassSource,
}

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
    Ramp { ramp: RampId, t: Tween<f32>, alpha: f32 },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GradientStyle {
    pub from: Color,
    pub to: Color,
    pub horizontal: bool,
    pub radius: f32,
    pub corners: Corners,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RadialStyle {
    pub from: Color,
    pub to: Color,
    pub centre: [f32; 2],
    pub reach: f32,
    pub middle: [f32; 2],
    pub blur: f32,
    pub radius: f32,
}

impl RadialStyle {
    pub fn new(from: Color, to: Color, centre: [f32; 2], reach: f32) -> Self {
        Self { from, to, centre, reach: reach.max(f32::EPSILON), middle: [0.5, 0.5], blur: 0.0, radius: 0.0 }
    }

    pub fn middle(self, at: f32, share: f32) -> Self {
        Self { middle: [at.clamp(f32::EPSILON, 1.0 - f32::EPSILON), share.clamp(0.0, 1.0)], ..self }
    }

    pub fn blur(self, blur: f32) -> Self {
        Self { blur: blur.max(0.0), ..self }
    }

    pub fn radius(self, radius: f32) -> Self {
        Self { radius, ..self }
    }
}

impl GradientStyle {
    pub fn new(from: Color, to: Color, horizontal: bool) -> Self {
        Self { from, to, horizontal, radius: 0.0, corners: Corners::ROUND }
    }

    pub fn radius(self, radius: f32) -> Self {
        Self { radius, ..self }
    }

    pub fn corners(self, corners: Corners) -> Self {
        Self { corners, ..self }
    }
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
    pub grain: bool,
}

impl RectStyle {
    pub fn fill(color: Color) -> Self {
        Self::paint(Paint::Solid(color))
    }

    pub fn paint(fill: Paint) -> Self {
        Self { fill, stroke: None, radius: 0.0, corners: Corners::ROUND, grain: false }
    }

    pub fn grained(self) -> Self {
        Self { grain: true, ..self }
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
    Grained(Color),
    Gradient { top: Color, bottom: Color, y_top: f32, y_bottom: f32 },
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct BandEdges {
    pub a0: f32,
    pub a1: f32,
    pub b0: f32,
    pub b1: f32,
}

impl BandEdges {
    pub fn lerp(self, to: BandEdges, fraction: f32) -> BandEdges {
        let m = |a: f32, b: f32| a + (b - a) * fraction;
        BandEdges { a0: m(self.a0, to.a0), a1: m(self.a1, to.a1), b0: m(self.b0, to.b0), b1: m(self.b1, to.b1) }
    }

    pub fn at(self, u: f32, curvature: f32) -> (f32, f32) {
        let (e, _) = band_ease(u, curvature);
        (self.a0 + (self.b0 - self.a0) * e, self.a1 + (self.b1 - self.a1) * e)
    }

    pub fn span(self) -> (f32, f32) {
        (self.a0.min(self.a1).min(self.b0).min(self.b1), self.a0.max(self.a1).max(self.b0).max(self.b1))
    }

    pub fn finite(x: (f32, f32), edges: &Tween<BandEdges>, curvature: f32) -> bool {
        let all = |e: BandEdges| [e.a0, e.a1, e.b0, e.b1];
        [x.0, x.1, curvature].into_iter().chain(all(edges.from)).chain(all(edges.to)).all(f32::is_finite)
    }

    pub fn crossed(edges: &Tween<BandEdges>) -> bool {
        let gaps = [edges.from.a0 - edges.from.a1, edges.from.b0 - edges.from.b1, edges.to.a0 - edges.to.a1, edges.to.b0 - edges.to.b1];
        gaps.iter().any(|g| *g > 0.0) && gaps.iter().any(|g| *g < 0.0)
    }
}

pub const BAND_EASE_STEPS: u32 = 8;

pub fn band_ease(u: f32, curvature: f32) -> (f32, f32) {
    let u = u.clamp(0.0, 1.0);
    if curvature <= 0.0 {
        return (u, 1.0);
    }
    let c = curvature.min(0.99);
    let x = |t: f32| {
        let s = 1.0 - t;
        3.0 * c * t * s * s + 3.0 * (1.0 - c) * t * t * s + t * t * t
    };
    let dx = |t: f32| {
        let s = 1.0 - t;
        3.0 * c * s * s - 6.0 * c * t * s + 6.0 * (1.0 - c) * t * s - 3.0 * (1.0 - c) * t * t + 3.0 * t * t
    };
    let mut t = u;
    for _ in 0..BAND_EASE_STEPS {
        let d = dx(t);
        if d > 1e-6 {
            t = (t - (x(t) - u) / d).clamp(0.0, 1.0);
        }
    }
    let y = t * t * (3.0 - 2.0 * t);
    let dy = 6.0 * t * (1.0 - t);
    let d = dx(t);
    (y, if d > 1e-6 { dy / d } else { 0.0 })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BandPaint {
    Solid(Color),
    Grained(Color),
    Hatch(Hatch),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BandStyle {
    pub paint: BandPaint,
    pub curvature: f32,
    pub tiled: bool,
}

impl BandStyle {
    pub fn solid(color: Color) -> Self {
        Self { paint: BandPaint::Solid(color), curvature: 0.0, tiled: false }
    }

    pub fn grained(color: Color) -> Self {
        Self { paint: BandPaint::Grained(color), curvature: 0.0, tiled: false }
    }

    pub fn hatch(hatch: Hatch) -> Self {
        Self { paint: BandPaint::Hatch(hatch), curvature: 0.0, tiled: false }
    }

    pub fn curvature(self, curvature: f32) -> Self {
        Self { curvature, ..self }
    }

    pub fn tiled(self) -> Self {
        Self { tiled: true, ..self }
    }
}

pub const HATCH_STEPS_PER_PX: f32 = 16.0;

pub fn pack_hatch(pitch: f32, width: f32) -> f32 {
    let q = |v: f32| (v * HATCH_STEPS_PER_PX).round().clamp(0.0, 255.0);
    q(pitch) * 256.0 + q(width)
}

const JOINT_STYLES: usize = 32;
const JOINT_SLOP: f32 = 1.0 / 64.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct JointStyle {
    color: u32,
    stroke: [u32; 3],
    flags: u8,
    clip: u16,
}

#[derive(Clone, Copy, Debug)]
struct Joint {
    style: JointStyle,
    end: Point,
    at: usize,
    dir: (f32, f32),
    scale: Point,
}

fn joint_code((dx, dy): (f32, f32)) -> u32 {
    let turn = (dy.atan2(dx) + std::f32::consts::PI) / std::f32::consts::TAU;
    1 + (turn.clamp(0.0, 1.0) * 65534.0).round() as u32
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
    pub blur: f32,
    pub source: GlassSource,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Stamp(u64);

impl Stamp {
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Stamp(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn of(content: u64) -> Self {
        Stamp(content | 1 << 63)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Owner {
    pub key: Key,
    pub reach: Reach,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum MarkKind {
    Shape,
    Text,
    Number,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltMark {
    pub key: Key,
    pub slot: u16,
    pub kind: MarkKind,
    pub start: u32,
    pub len: u32,
    pub owner: Option<Owner>,
    pub laid: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltHit {
    pub key: Key,
    pub slot: u16,
    pub clip: u16,
    pub rect: Tween<Rect>,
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
    pub(crate) rides: Vec<(Key, Key)>,
    pub(crate) clips: Vec<Rect>,
    pub(crate) hits: Vec<BuiltHit>,
    pub(crate) nodes: Vec<BuiltNode>,
    pub(crate) items: Vec<BuiltItem>,
    pub(crate) faults: Vec<Fault>,
    pub(crate) clock: Option<i32>,
    pub(crate) fresh: Vec<u32>,
    pub(crate) groups: u32,
    pub(crate) kept: u32,
    pub(crate) bound: Option<u64>,
    pub(crate) dropped: Vec<Key>,
    refused_slots: Vec<(Key, FaultKind)>,
    refused_clips: Vec<[u32; 4]>,
    aliases: Vec<Key>,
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
        self.kept as usize
    }

    pub fn faults(&self) -> &[Fault] {
        &self.faults
    }

    pub(crate) fn ends(&self) -> (usize, usize, usize) {
        (self.marks.len(), self.hits.len(), self.nodes.len())
    }

    fn clear(&mut self) {
        self.marks.clear();
        self.records.clear();
        self.slots.clear();
        self.rides.clear();
        self.clips.clear();
        self.hits.clear();
        self.nodes.clear();
        self.items.clear();
        self.faults.clear();
        self.clock = None;
        self.fresh.clear();
        self.groups = 0;
        self.kept = 0;
        self.bound = None;
        self.dropped.clear();
        self.refused_slots.clear();
        self.refused_clips.clear();
        self.aliases.clear();
    }
}

fn laid_box(text: &ShapedText) -> Option<Rect> {
    let x0 = text.glyphs.iter().map(|g| g.x).min()? as f32;
    let y0 = text.glyphs.iter().map(|g| g.y).min()? as f32;
    let y1 = text.glyphs.iter().map(|g| g.y).max()? as f32;
    Some(Rect::new(x0, y0 - text.ascent, x0 + text.width, y1 + text.descent))
}

pub(crate) type ClipMap = HashMap<[u32; 4], u16, BuildHasherDefault<StableHasher>>;

pub(crate) fn clip_bits(rect: Rect) -> [u32; 4] {
    rect.to_array().map(|v| (v + 0.0).to_bits())
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Pick {
    slot: SlotId,
    clip: ClipId,
    parent: Option<NodeId>,
    raw: u8,
}

#[derive(Clone, Copy, PartialEq)]
struct Context {
    slot: Option<Key>,
    slot_refused: bool,
    clip: Option<[u32; 4]>,
    clip_refused: bool,
    parent: Option<Key>,
    parent_refused: bool,
    owner: Option<(Key, [u32; 8])>,
}

#[derive(Clone, Copy)]
struct Committed {
    stamp: Stamp,
    context: Context,
    clips: (u16, u16),
    slots: (u32, u32),
    uses: (u32, u32),
    keepable: bool,
    kept: bool,
    built: u64,
    owned: u32,
}

#[derive(Clone, Copy)]
struct Mark {
    marks: u32,
    records: u32,
    hits: u32,
    nodes: u32,
    clips: u32,
    slots: u32,
    undo: u32,
    claimed: u32,
}

#[derive(Clone, Copy)]
struct Open {
    key: Key,
    stamp: Stamp,
    body: u32,
    entry: Pick,
    context: Context,
    at: Mark,
    declared: u32,
    uses: u32,
    writes: u32,
    item: u32,
    owned: u32,
    fault: bool,
    raw: bool,
    duplicate: bool,
}

#[derive(Clone, Copy)]
struct Join {
    key: Key,
    slot: Option<SlotId>,
    started: bool,
    at: Mark,
    pick: Pick,
    fault: bool,
}

#[derive(Clone, Copy)]
enum Parent {
    Active,
    Index(NodeId),
    Key(Key),
}

#[derive(Default)]
pub struct SceneBuilder {
    build: Build,
    slot_keys: KeyMap<u16>,
    slot_body: Vec<u32>,
    slot_epoch: Vec<u32>,
    clip_index: ClipMap,
    clip_body: Vec<u32>,
    clip_epoch: Vec<u32>,
    node_epoch: Vec<u32>,
    mark_keys: KeyMap<()>,
    node_keys: KeyMap<u32>,
    mark_owner: KeyMap<(Key, u64)>,
    node_owner: KeyMap<(Key, u64)>,
    owner_writes: Vec<(bool, Key, Key)>,
    claimed: KeyMap<()>,
    claimed_new: Vec<Key>,
    build_no: u64,
    epoch: u32,
    build_epoch: u32,
    owned: usize,
    pick: Pick,
    owner: Option<Owner>,
    open: Option<Open>,
    join: Option<Join>,
    loose: bool,
    skipping: bool,
    bodies: u32,
    undo: Vec<(u16, Transform, u32)>,
    committed: KeyMap<Committed>,
    committed_to: Option<u64>,
    pending: KeyMap<Committed>,
    committed_clips: Vec<Rect>,
    declared: Vec<(Key, Transform)>,
    committed_declared: Vec<(Key, Transform)>,
    uses: Vec<Key>,
    committed_uses: Vec<Key>,
    verified: usize,
    broken: bool,
    joints: Vec<Joint>,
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

    pub fn ride(&mut self, key: Key, parent: Key, transform: Transform) -> SlotId {
        debug_assert!(!self.contained(), "a slot rides another only outside groups, whose kept replay knows no parent");
        self.build.rides.push((key, parent));
        self.declare(key, transform)
    }

    pub fn slot_transform(&self, key: Key) -> Option<Transform> {
        self.slot_keys.get(&key).map(|&id| self.build.slots[usize::from(id) - 1].1)
    }

    fn contained(&self) -> bool {
        self.open.is_some() || self.join.is_some()
    }

    fn declare(&mut self, key: Key, transform: Transform) -> SlotId {
        let body = self.open.map_or(0, |o| o.body);
        if let Some(&id) = self.slot_keys.get(&key) {
            let i = usize::from(id) - 1;
            if self.contained() {
                self.undo.push((id, self.build.slots[i].1, self.slot_body[i]));
            }
            self.build.slots[i].1 = transform;
            self.slot_body[i] = body;
            return SlotId { id: u32::from(id), epoch: self.slot_epoch[i] };
        }
        if self.build.slots.len() == SLOT_LIMIT {
            self.fault(FaultKind::SlotLimit, key);
            return self.refuse_slot(key, FaultKind::SlotLimit);
        }
        self.build.slots.push((key, transform));
        self.slot_body.push(body);
        self.slot_epoch.push(self.epoch);
        let id = self.build.slots.len() as u16;
        self.slot_keys.insert(key, id);
        SlotId { id: u32::from(id), epoch: self.epoch }
    }

    fn refuse_slot(&mut self, key: Key, kind: FaultKind) -> SlotId {
        self.build.refused_slots.push((key, kind));
        SlotId { id: REFUSED + (self.build.refused_slots.len() - 1) as u32, epoch: self.epoch }
    }

    pub fn clip(&mut self, rect: Rect) -> ClipId {
        let bits = clip_bits(rect);
        let body = self.open.map_or(0, |o| o.body);
        if let Some(&id) = self.clip_index.get(&bits) {
            #[cfg(test)]
            crate::work::add(&crate::work::CLIP_COMPARES, 1);
            let i = usize::from(id) - 1;
            self.clip_body[i] = body;
            return ClipId { id: u32::from(id), epoch: self.clip_epoch[i] };
        }
        if self.build.clips.len() == CLIP_LIMIT {
            self.fault(FaultKind::ClipLimit, Key::of(bits));
            self.build.refused_clips.push(bits);
            return ClipId { id: REFUSED + (self.build.refused_clips.len() - 1) as u32, epoch: self.epoch };
        }
        self.build.clips.push(rect);
        self.clip_body.push(body);
        self.clip_epoch.push(self.epoch);
        let id = self.build.clips.len() as u16;
        self.clip_index.insert(bits, id);
        ClipId { id: u32::from(id), epoch: self.epoch }
    }

    pub fn set_slot(&mut self, slot: SlotId) {
        self.pick.slot = slot;
        self.pick.raw |= RAW_SLOT;
    }

    pub fn select_slot(&mut self, key: Key) -> SlotId {
        self.pick.raw &= !RAW_SLOT;
        let Some(&id) = self.slot_keys.get(&key) else {
            self.pick.slot = self.refuse_slot(key, FaultKind::UndeclaredSlot);
            return self.pick.slot;
        };
        let i = usize::from(id) - 1;
        if let Some(o) = self.open
            && self.slot_body[i] != o.body
        {
            self.slot_body[i] = o.body;
            self.uses.push(key);
        }
        self.pick.slot = SlotId { id: u32::from(id), epoch: self.slot_epoch[i] };
        self.pick.slot
    }

    fn uses_hold(&self, c: &Committed) -> bool {
        self.committed_uses[c.uses.0 as usize..c.uses.1 as usize].iter().all(|k| self.slot_keys.contains_key(k))
    }

    pub fn set_clip(&mut self, clip: ClipId) {
        self.pick.clip = clip;
        self.pick.raw |= RAW_CLIP;
    }

    pub fn set_parent(&mut self, parent: Option<NodeId>) {
        self.pick.parent = parent;
        self.pick.raw |= RAW_PARENT;
    }

    fn replay_fits(&self, c: &Committed) -> bool {
        let replay = &self.committed_declared[c.slots.0 as usize..c.slots.1 as usize];
        if self.build.slots.len() + replay.len() <= SLOT_LIMIT {
            return true;
        }
        let mut new: KeyMap<()> = KeyMap::default();
        for (k, _) in replay {
            if !self.slot_keys.contains_key(k) {
                new.insert(*k, ());
            }
        }
        self.build.slots.len() + new.len() <= SLOT_LIMIT
    }

    fn this_build(&self, epoch: u32) -> bool {
        epoch.wrapping_sub(self.build_epoch) <= self.epoch.wrapping_sub(self.build_epoch)
    }

    fn slot_handle(&self, s: SlotId) -> Handle {
        match s.id {
            0 => Handle::None,
            id if id >= REFUSED => {
                let n = (id - REFUSED) as usize;
                if self.this_build(s.epoch) && n < self.build.refused_slots.len() { Handle::Refused(n) } else { Handle::Stale }
            }
            id => {
                let i = id as usize - 1;
                if self.slot_epoch.get(i) == Some(&s.epoch) { Handle::Live(i) } else { Handle::Stale }
            }
        }
    }

    fn clip_handle(&self, c: ClipId) -> Handle {
        match c.id {
            0 => Handle::None,
            id if id >= REFUSED => {
                let n = (id - REFUSED) as usize;
                if self.this_build(c.epoch) && n < self.build.refused_clips.len() { Handle::Refused(n) } else { Handle::Stale }
            }
            id => {
                let i = id as usize - 1;
                if self.clip_epoch.get(i) == Some(&c.epoch) { Handle::Live(i) } else { Handle::Stale }
            }
        }
    }

    fn node_handle(&self, n: NodeId) -> NodeUse {
        match n.0 {
            NO_NODE if self.this_build(n.1) => NodeUse::Absent,
            NO_NODE => NodeUse::Stale,
            id if id >= REFUSED => match self.build.aliases.get((id - REFUSED) as usize) {
                Some(&key) if self.this_build(n.1) => NodeUse::Alias(key),
                _ => NodeUse::Stale,
            },
            id => {
                if self.node_epoch.get(id as usize) == Some(&n.1) { NodeUse::Live(id as usize) } else { NodeUse::Stale }
            }
        }
    }

    fn slot_key(&self, s: SlotId) -> Key {
        match self.slot_handle(s) {
            Handle::Live(i) => self.build.slots[i].0,
            Handle::Refused(n) => self.build.refused_slots[n].0,
            Handle::None | Handle::Stale => Key::default(),
        }
    }

    fn clip_key(&self, c: ClipId) -> [u32; 4] {
        match self.clip_handle(c) {
            Handle::Live(i) => clip_bits(self.build.clips[i]),
            Handle::Refused(n) => self.build.refused_clips[n],
            Handle::None | Handle::Stale => [0; 4],
        }
    }

    fn node_key(&self, n: NodeId) -> Option<Key> {
        match self.node_handle(n) {
            NodeUse::Live(i) => Some(self.build.nodes[i].node.key),
            NodeUse::Alias(key) => Some(key),
            NodeUse::Absent | NodeUse::Stale => None,
        }
    }

    fn context(&self) -> Context {
        let p = self.pick;
        let (slot, clip) = (self.slot_handle(p.slot), self.clip_handle(p.clip));
        Context {
            slot: (slot != Handle::None).then(|| self.slot_key(p.slot)),
            slot_refused: matches!(slot, Handle::Refused(_) | Handle::Stale),
            clip: (clip != Handle::None).then(|| self.clip_key(p.clip)),
            clip_refused: matches!(clip, Handle::Refused(_) | Handle::Stale),
            parent: p.parent.and_then(|n| self.node_key(n)),
            parent_refused: p.parent.is_some_and(|n| n.0 == NO_NODE || self.node_handle(n) == NodeUse::Stale),
            owner: self.owner.map(|o| (o.key, o.reach.bits())),
        }
    }

    fn prefix_holds(&mut self, clips: usize) -> bool {
        while !self.broken && self.verified < clips {
            #[cfg(test)]
            crate::work::add(&crate::work::CLIP_COMPARES, 1);
            let v = self.verified;
            if self.committed_clips.get(v).map(|&c| clip_bits(c)) == Some(clip_bits(self.build.clips[v])) {
                self.verified += 1;
            } else {
                self.broken = true;
            }
        }
        !self.broken
    }

    fn fault(&mut self, kind: FaultKind, key: Key) {
        let dropped = if let Some(o) = &mut self.open {
            if o.fault {
                return;
            }
            o.fault = true;
            Some(o.key)
        } else if let Some(j) = &mut self.join {
            if j.fault {
                return;
            }
            j.fault = true;
            Some(j.key)
        } else {
            None
        };
        self.build.faults.push(Fault { kind, key, dropped });
    }

    fn dropping(&self) -> bool {
        self.open.is_some_and(|o| o.fault) || self.join.is_some_and(|j| j.fault)
    }

    fn admit(&mut self, parent: Option<(NodeId, bool)>) -> Option<Option<Key>> {
        if self.dropping() {
            return None;
        }
        let p = self.pick;
        let (slot, clip) = (self.slot_handle(p.slot), self.clip_handle(p.clip));
        let node = parent.map(|(n, explicit)| (n, explicit, self.node_handle(n)));
        let mut raw = false;
        if let Some(o) = self.open {
            let body_slot = matches!(slot, Handle::Live(i) if self.slot_body[i] == o.body);
            if !(matches!(slot, Handle::None | Handle::Refused(_)) || body_slot || p.slot == o.entry.slot) {
                self.fault(FaultKind::OutsideSelection, self.slot_key(p.slot));
                return None;
            }
            raw |= !body_slot && !(slot == Handle::None && o.entry.slot.id == 0) && p.raw & RAW_SLOT != 0;
            let body_clip = matches!(clip, Handle::Live(i) if self.clip_body[i] == o.body);
            if !(matches!(clip, Handle::None | Handle::Refused(_)) || body_clip || p.clip == o.entry.clip) {
                self.fault(FaultKind::OutsideSelection, Key::of(self.clip_key(p.clip)));
                return None;
            }
            raw |= !body_clip && !(clip == Handle::None && o.entry.clip.id == 0) && p.raw & RAW_CLIP != 0;
            if let Some((n, explicit, NodeUse::Live(_) | NodeUse::Alias(_))) = node
                && !matches!(self.node_handle(n), NodeUse::Live(i) if i >= o.at.nodes as usize)
            {
                if self.node_key(n) != o.entry.parent.and_then(|e| self.node_key(e)) {
                    self.fault(FaultKind::OutsideSelection, self.node_key(n).unwrap_or_default());
                    return None;
                }
                raw |= explicit;
            }
            raw |= matches!(node, Some((_, true, NodeUse::Absent))) && o.entry.parent.is_some();
        }
        let contained = self.contained();
        match slot {
            Handle::Refused(n) => {
                let (key, kind) = self.build.refused_slots[n];
                if contained || kind == FaultKind::UndeclaredSlot {
                    self.fault(kind, key);
                }
                return None;
            }
            Handle::Stale => {
                self.fault(FaultKind::OutsideSelection, Key::default());
                return None;
            }
            Handle::None | Handle::Live(_) => {}
        }
        match clip {
            Handle::Refused(n) => {
                if contained {
                    self.fault(FaultKind::ClipLimit, Key::of(self.build.refused_clips[n]));
                }
                return None;
            }
            Handle::Stale => {
                self.fault(FaultKind::OutsideSelection, Key::default());
                return None;
            }
            Handle::None | Handle::Live(_) => {}
        }
        let parent = match node {
            None => None,
            Some((_, _, NodeUse::Stale)) => {
                self.fault(FaultKind::OutsideSelection, Key::default());
                return None;
            }
            Some((n, _, _)) => self.node_key(n),
        };
        if raw && let Some(o) = &mut self.open {
            o.raw = true;
        }
        Some(parent)
    }

    fn claim(&mut self, node: bool, key: Key) -> bool {
        let log = self.contained();
        let group = self.open.map(|o| o.key);
        let owners = if node { &self.node_owner } else { &self.mark_owner };
        if let Some(&(g, built)) = owners.get(&key)
            && Some(g) != group
            && self.committed.get(&g).is_some_and(|c| c.built == built)
        {
            match self.pending.get(&g) {
                Some(c) if c.kept => return false,
                Some(_) => {}
                None => {
                    if self.claimed.insert(g, ()).is_none() && log {
                        self.claimed_new.push(g);
                    }
                }
            }
        }
        if let Some(o) = &mut self.open {
            o.owned += 1;
            self.owner_writes.push((node, key, o.key));
        }
        true
    }

    fn claim_mark(&mut self, key: Key) -> bool {
        self.mark_keys.insert(key, ()).is_none() && self.claim(false, key)
    }

    fn claim_node(&mut self, key: Key) -> Result<(), NodeId> {
        if let Some(&winner) = self.node_keys.get(&key) {
            return Err(NodeId(winner, self.node_epoch[winner as usize]));
        }
        if !self.claim(true, key) {
            self.build.aliases.push(key);
            return Err(NodeId(REFUSED + (self.build.aliases.len() - 1) as u32, self.epoch));
        }
        Ok(())
    }

    fn checkpoint(&self) -> Mark {
        let b = &self.build;
        Mark {
            marks: b.marks.len() as u32,
            records: b.records.len() as u32,
            hits: b.hits.len() as u32,
            nodes: b.nodes.len() as u32,
            clips: b.clips.len() as u32,
            slots: b.slots.len() as u32,
            undo: self.undo.len() as u32,
            claimed: self.claimed_new.len() as u32,
        }
    }

    pub fn group(&mut self, key: Key, stamp: Stamp) -> bool {
        assert!(self.open.is_none(), "scene groups do not nest");
        assert!(self.join.is_none(), "a scene group cannot open inside an open joined mark");
        self.loose = false;
        let duplicate = self.pending.contains_key(&key);
        let clips = self.build.clips.len();
        let context = self.context();
        let kept = match self.committed.get(&key).copied().filter(|_| !duplicate) {
            Some(c) if self.build.bound.is_some() && c.keepable && !(context.slot_refused || context.clip_refused || context.parent_refused) && c.stamp == stamp && c.context == context && clips == usize::from(c.clips.0) && !self.claimed.contains_key(&key) && self.uses_hold(&c) && self.replay_fits(&c) && self.prefix_holds(clips) => Some(c),
            _ => None,
        };
        let b = &mut self.build;
        let item = b.items.len() as u32;
        b.items.push(BuiltItem {
            group: Some((key, stamp)),
            kept: kept.is_some(),
            marks: b.marks.len() as u32,
            hits: b.hits.len() as u32,
            nodes: b.nodes.len() as u32,
        });
        b.groups += 1;
        if kept.is_some() {
            b.kept += 1;
        } else {
            b.fresh.push(item);
        }
        if let Some(c) = kept {
            for (i, rect) in self.committed_clips[clips..usize::from(c.clips.1)].iter().enumerate() {
                b.clips.push(*rect);
                self.clip_body.push(0);
                self.clip_epoch.push(self.epoch);
                self.clip_index.insert(clip_bits(*rect), (clips + i + 1) as u16);
            }
            let start = self.declared.len() as u32;
            for i in c.slots.0..c.slots.1 {
                let (k, t) = self.committed_declared[i as usize];
                self.declared.push((k, t));
                self.declare(k, t);
            }
            let slots = (start, self.declared.len() as u32);
            let first = self.uses.len() as u32;
            self.uses.extend_from_slice(&self.committed_uses[c.uses.0 as usize..c.uses.1 as usize]);
            let uses = (first, self.uses.len() as u32);
            self.owned += c.owned as usize;
            self.pending.insert(key, Committed { slots, uses, kept: true, ..c });
            return true;
        }
        self.bodies += 1;
        let entry = Pick { raw: 0, ..self.pick };
        self.pick = entry;
        self.open = Some(Open {
            key,
            stamp,
            body: self.bodies,
            entry,
            context,
            at: self.checkpoint(),
            declared: self.declared.len() as u32,
            uses: self.uses.len() as u32,
            writes: self.owner_writes.len() as u32,
            item,
            owned: 0,
            fault: duplicate,
            raw: false,
            duplicate,
        });
        if duplicate {
            self.build.faults.push(Fault { kind: FaultKind::DuplicateGroup, key, dropped: Some(key) });
        }
        false
    }

    pub fn end_group(&mut self) -> GroupEnd {
        assert!(self.join.is_none(), "a scene group cannot close with a joined mark open inside it");
        let open = self.open.take().expect("end_group without an open group");
        self.pick = open.entry;
        if open.fault {
            self.discard(&open);
        } else {
            self.undo.truncate(open.at.undo as usize);
            self.claimed_new.truncate(open.at.claimed as usize);
        }
        if open.duplicate {
            return GroupEnd::Dropped;
        }
        let end = self.build.clips.len() as u16;
        let record = Committed {
            stamp: open.stamp,
            context: open.context,
            clips: (open.at.clips as u16, end),
            slots: (open.declared, self.declared.len() as u32),
            uses: (open.uses, self.uses.len() as u32),
            keepable: !open.fault && !open.raw,
            kept: false,
            built: self.build_no,
            owned: open.owned,
        };
        self.pending.insert(open.key, record);
        if open.fault {
            self.build.dropped.push(open.key);
            return GroupEnd::Dropped;
        }
        self.owned += open.owned as usize;
        GroupEnd::Built
    }

    fn rollback(&mut self, at: Mark) {
        let b = &mut self.build;
        for m in b.marks.drain(at.marks as usize..) {
            self.mark_keys.remove(&m.key);
        }
        b.records.truncate(at.records as usize);
        self.joints.retain(|j| j.at < at.records as usize);
        b.hits.truncate(at.hits as usize);
        for n in b.nodes.drain(at.nodes as usize..) {
            self.node_keys.remove(&n.node.key);
        }
        self.node_epoch.truncate(at.nodes as usize);
        for r in b.clips.drain(at.clips as usize..) {
            self.clip_index.remove(&clip_bits(r));
        }
        self.clip_body.truncate(at.clips as usize);
        self.clip_epoch.truncate(at.clips as usize);
        for (k, _) in b.slots.drain(at.slots as usize..) {
            self.slot_keys.remove(&k);
        }
        self.slot_body.truncate(at.slots as usize);
        self.slot_epoch.truncate(at.slots as usize);
        while self.undo.len() > at.undo as usize {
            let (id, t, body) = self.undo.pop().expect("undo entry");
            if usize::from(id) <= b.slots.len() {
                b.slots[usize::from(id) - 1].1 = t;
                self.slot_body[usize::from(id) - 1] = body;
            }
        }
        for g in self.claimed_new.drain(at.claimed as usize..) {
            self.claimed.remove(&g);
        }
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn reselect(&mut self, at: Pick) {
        if self.slot_handle(self.pick.slot) == Handle::Stale {
            self.pick.slot = at.slot;
        }
        if self.clip_handle(self.pick.clip) == Handle::Stale {
            self.pick.clip = at.clip;
        }
        if self.pick.parent.is_some_and(|n| self.node_handle(n) == NodeUse::Stale) {
            self.pick.parent = at.parent;
        }
    }

    fn discard(&mut self, o: &Open) {
        self.rollback(o.at);
        self.declared.truncate(o.declared as usize);
        self.uses.truncate(o.uses as usize);
        self.owner_writes.truncate(o.writes as usize);
        let b = &mut self.build;
        b.items.truncate(o.item as usize);
        b.fresh.pop();
        b.groups -= 1;
    }

    pub fn join(&mut self, key: Key) {
        assert!(self.join.is_none(), "joined marks do not nest");
        self.join = Some(Join { key, slot: None, started: false, at: self.checkpoint(), pick: self.pick, fault: false });
    }

    pub fn end_join(&mut self) {
        self.skipping = false;
        let Some(j) = self.join.take() else { return };
        if j.fault {
            self.rollback(j.at);
            self.reselect(j.pick);
        } else if self.open.is_none() {
            self.undo.truncate(j.at.undo as usize);
            self.claimed_new.truncate(j.at.claimed as usize);
        }
    }

    fn join_member(&mut self, key: Key) -> bool {
        let Some(j) = &mut self.join else { return true };
        let slot = j.slot;
        match slot {
            None => {
                j.slot = Some(self.pick.slot);
                true
            }
            Some(s) if s == self.pick.slot => true,
            Some(_) => {
                self.fault(FaultKind::JoinOffSlot, key);
                false
            }
        }
    }

    pub fn bind(&mut self, scene: &crate::Scene) {
        let received = scene.received();
        if self.committed_to != Some(received) {
            self.forget();
        }
        self.build.bound = Some(received);
    }

    pub fn forget(&mut self) {
        self.committed.clear();
        self.committed_to = None;
        self.committed_clips.clear();
        self.committed_declared.clear();
        self.committed_uses.clear();
        self.mark_owner.clear();
        self.node_owner.clear();
    }

    pub fn clear(&mut self) {
        self.build.clear();
        self.slot_keys.clear();
        self.slot_body.clear();
        self.slot_epoch.clear();
        self.clip_index.clear();
        self.clip_body.clear();
        self.clip_epoch.clear();
        self.node_epoch.clear();
        self.mark_keys.clear();
        self.node_keys.clear();
        self.owner_writes.clear();
        self.claimed.clear();
        self.claimed_new.clear();
        self.pending.clear();
        self.declared.clear();
        self.uses.clear();
        self.undo.clear();
        self.owned = 0;
        self.pick = Pick::default();
        self.owner = None;
        self.open = None;
        self.join = None;
        self.loose = false;
        self.skipping = false;
        self.bodies = 0;
        self.verified = 0;
        self.broken = false;
        self.joints.clear();
        self.epoch = self.epoch.wrapping_add(1);
        self.build_epoch = self.epoch;
    }

    pub(crate) fn build_mut(&mut self) -> &mut Build {
        assert!(self.open.is_none(), "a scene group is still open");
        assert!(self.join.is_none(), "a joined mark is still open");
        &mut self.build
    }

    pub(crate) fn commit(&mut self, received: u64) {
        std::mem::swap(&mut self.committed, &mut self.pending);
        self.committed_to = Some(received);
        self.committed_clips.clear();
        self.committed_clips.extend_from_slice(&self.build.clips);
        std::mem::swap(&mut self.committed_declared, &mut self.declared);
        std::mem::swap(&mut self.committed_uses, &mut self.uses);
        for (node, key, group) in self.owner_writes.drain(..) {
            let owners = if node { &mut self.node_owner } else { &mut self.mark_owner };
            owners.insert(key, (group, self.build_no));
        }
        if self.mark_owner.len() + self.node_owner.len() > 2 * self.owned + 1024 {
            let committed = &self.committed;
            let live = |e: &mut (Key, u64)| committed.get(&e.0).is_some_and(|c| c.built == e.1);
            self.mark_owner.retain(|_, e| live(e));
            self.node_owner.retain(|_, e| live(e));
        }
        self.build_no += 1;
        self.clear();
        self.build.bound = Some(received);
    }

    fn item(&mut self) {
        if self.open.is_none() && !self.loose {
            self.loose = true;
            let b = &mut self.build;
            b.fresh.push(b.items.len() as u32);
            b.items.push(BuiltItem { group: None, kept: false, marks: b.marks.len() as u32, hits: b.hits.len() as u32, nodes: b.nodes.len() as u32 });
        }
    }

    pub fn own(&mut self, owner: Option<(Key, Reach)>) -> Option<(Key, Reach)> {
        let before = self.owner.map(|o| (o.key, o.reach));
        self.owner = owner.map(|(key, reach)| Owner { key, reach });
        before
    }

    fn begin(&mut self, key: Key) {
        self.begin_mark(key, MarkKind::Shape, None);
    }

    fn begin_mark(&mut self, key: Key, kind: MarkKind, laid: Option<Rect>) {
        self.skipping = true;
        self.item();
        if self.admit(None).is_none() || !self.join_member(key) {
            return;
        }
        let (key, kind) = match &mut self.join {
            Some(j) if j.started => {
                self.skipping = false;
                return;
            }
            Some(j) => {
                j.started = true;
                (j.key, MarkKind::Text)
            }
            None => (key, kind),
        };
        if !self.claim_mark(key) {
            self.fault(FaultKind::DuplicateMark, key);
            return;
        }
        self.skipping = false;
        self.build.marks.push(BuiltMark { key, slot: self.pick.slot.id as u16, kind, start: self.build.records.len() as u32, len: 0, owner: self.owner, laid });
    }

    fn push(&mut self, mut r: Record) {
        if self.skipping {
            return;
        }
        r.slot = self.pick.slot.id as u16;
        r.clip = self.pick.clip.id as u16;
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
        if style.grain {
            r.flags |= flag::GRAIN;
        }
        r.b = [style.radius, stroke.width, 0.0, 0.0];
        match style.fill {
            Paint::Solid(c) => {
                r.color = c.0;
                r.color2 = stroke.color.0;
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

    pub fn gradient(&mut self, key: Key, rect: impl Into<Tween<Rect>>, style: &GradientStyle) {
        let t = rect.into();
        self.begin(key);
        let (a, f, two) = Self::two(t.to.to_array(), t.from.to_array());
        let horizontal = if style.horizontal { flag::GRADIENT_HORIZONTAL } else { 0 };
        self.push(Record {
            a,
            f,
            b: [style.radius, 0.0, 0.0, 0.0],
            kind: kind::RECT,
            flags: two | style.corners.0 | flag::GRADIENT | horizontal,
            color: style.from.0,
            color2: style.to.0,
            ..Record::default()
        });
    }

    pub fn radial(&mut self, key: Key, rect: Rect, style: &RadialStyle) {
        self.begin(key);
        let [cx, cy] = style.centre;
        self.push(Record {
            a: rect.to_array(),
            f: [style.middle[0], style.middle[1], style.blur / style.reach, 0.0],
            b: [style.radius, cx, cy, style.reach],
            kind: kind::RECT,
            flags: flag::GRADIENT,
            color: style.from.0,
            color2: style.to.0,
            ..Record::default()
        });
    }

    pub fn text(&mut self, key: Key, origin: impl Into<Tween<Point>>, text: &ShapedText, color: Color) {
        self.text_inner(key, origin.into(), text, color, 0);
    }

    pub fn sliding_text(&mut self, key: Key, origin: Point, text: &ShapedText, color: Color) {
        self.text_inner(key, origin.into(), text, color, flag::HORIZONTAL_SUBPIXEL);
    }

    fn text_inner(&mut self, key: Key, o: Tween<Point>, text: &ShapedText, color: Color, flags: u8) {
        let kind = if text.number && text.pills.is_empty() { MarkKind::Number } else { MarkKind::Text };
        self.begin_mark(key, kind, laid_box(text));
        let faded = |c: Color| Color::rgba(c.r(), c.g(), c.b(), ((u16::from(c.a()) * u16::from(color.a()) + 127) / 255) as u8);
        for pill in &text.pills {
            let Some(g) = text.glyphs.get(pill.first as usize).filter(|_| pill.first < pill.end && pill.end as usize <= text.glyphs.len()) else { continue };
            let (x0, y0) = (g.x as f32 + pill.lead, g.y as f32 - text.ascent);
            let (x1, y1) = (x0 + pill.width, g.y as f32 + text.descent);
            let at = |p: Point| [p.x + x0, p.y + y0, p.x + x1, p.y + y1];
            let (a, f, two) = Self::two(at(o.to), at(o.from));
            self.push(Record { a, f, b: [pill.radius, 0.0, 0.0, 0.0], kind: kind::RECT, flags: two | Corners::ROUND.0, color: faded(pill.plate).0, color2: Color::TRANSPARENT.0, ..Record::default() });
        }
        for (i, g) in text.glyphs.iter().enumerate() {
            let (dx, dy) = (g.x as f32, g.y as f32);
            let (a, f, two) = Self::two([o.to.x, o.to.y, dx, dy], [o.from.x, o.from.y, dx, dy]);
            let ink = text.pills.iter().find(|p| (p.first as usize..p.end as usize).contains(&i)).map_or(color, |p| faded(p.ink));
            self.push(Record { a, f, kind: kind::GLYPH, flags: two | flags, color: ink.0, color2: g.id.0, ..Record::default() });
        }
    }

    pub fn art(&mut self, key: Key, rect: Rect, art: ArtId, radius: f32, tint: Color) {
        self.art_lifted(key, rect, art, radius, tint, 0.0);
    }

    pub fn art_lifted(&mut self, key: Key, rect: Rect, art: ArtId, radius: f32, tint: Color, lift: f32) {
        self.art_toned(key, rect, art, radius, tint, lift, 0.0);
    }

    pub fn art_toned(&mut self, key: Key, rect: Rect, art: ArtId, radius: f32, tint: Color, lift: f32, grey: f32) {
        self.begin(key);
        self.push(Record {
            a: rect.to_array(),
            b: [radius, lift, 0.0, grey.clamp(0.0, 1.0)],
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
        self.push_capsule(Record { a, f, b: [width * 0.5, 0.0, 0.0, 0.0], kind: kind::CAPSULE, flags: two, color: color.0, ..Record::default() });
    }

    pub fn dashed(&mut self, key: Key, ends: impl Into<Tween<(Point, Point)>>, width: f32, color: Color, dash: (f32, f32), phase: f32) {
        let t = ends.into();
        self.begin(key);
        let (a, f, two) =
            Self::two([t.to.0.x, t.to.0.y, t.to.1.x, t.to.1.y], [t.from.0.x, t.from.0.y, t.from.1.x, t.from.1.y]);
        self.push_capsule(Record { a, f, b: [width * 0.5, dash.0.max(0.0), dash.1.max(0.0), phase], kind: kind::CAPSULE, flags: two, color: color.0, ..Record::default() });
    }

    fn push_capsule(&mut self, mut r: Record) {
        let at = self.build.records.len();
        let slot = self.pick.slot.id;
        let t = if slot == 0 { Transform::IDENTITY } else { self.build.slots.get(slot as usize - 1).map_or(Transform::IDENTITY, |(_, t)| *t) };
        let (dx, dy) = (r.a[2] - r.a[0], r.a[3] - r.a[1]);
        if self.skipping || (dx == 0.0 && dy == 0.0) || t.scale.x == 0.0 || t.scale.y == 0.0 {
            self.push(r);
            return;
        }
        let style = JointStyle { color: r.color, stroke: [r.b[0].to_bits(), r.b[1].to_bits(), r.b[2].to_bits()], flags: r.flags, clip: self.pick.clip.id as u16 };
        let placed = |x: f32, y: f32| Point::new(x * t.scale.x + t.translate.x, y * t.scale.y + t.translate.y);
        let (from, to, out) = (placed(r.a[0], r.a[1]), placed(r.a[2], r.a[3]), (dx * t.scale.x, dy * t.scale.y));
        let held = self.joints.iter().position(|j| j.style == style);
        if let Some(j) = held.map(|i| self.joints[i]).filter(|j| (j.end.x - from.x).abs() < JOINT_SLOP && (j.end.y - from.y).abs() < JOINT_SLOP)
            && let Some(p) = self.build.records.get_mut(j.at).filter(|p| p.kind == kind::CAPSULE && p.color == r.color)
        {
            r.color2 = joint_code((j.dir.0 / t.scale.x, j.dir.1 / t.scale.y));
            p.color2 = (p.color2 & 0xffff) | joint_code((out.0 / j.scale.x, out.1 / j.scale.y)) << 16;
        }
        self.push(r);
        let joint = Joint { style, end: to, at, dir: out, scale: t.scale };
        match held {
            Some(i) => self.joints[i] = joint,
            None if self.joints.len() < JOINT_STYLES => self.joints.push(joint),
            None => {
                self.joints.remove(0);
                self.joints.push(joint);
            }
        }
    }

    pub fn area(&mut self, key: Key, area: impl Into<Tween<Area>>, paint: &AreaPaint) {
        self.trapezoid(key, area.into(), paint, 0);
    }

    pub fn tiled_area(&mut self, key: Key, area: impl Into<Tween<Area>>, paint: &AreaPaint) {
        self.trapezoid(key, area.into(), paint, flag::TILED);
    }

    fn trapezoid(&mut self, key: Key, t: Tween<Area>, paint: &AreaPaint, extra: u8) {
        if t.from.bottom != t.to.bottom && t.from.bottom.to_bits() != t.to.bottom.to_bits() {
            self.skipping = true;
            self.fault(FaultKind::MovingBaseline, key);
            return;
        }
        self.begin(key);
        let arr = |a: Area| [a.x0, a.x1, a.top0, a.top1];
        let (a, f, two) = Self::two(arr(t.to), arr(t.from));
        let mut r = Record { a, f, kind: kind::TRAPEZOID, flags: two | extra, ..Record::default() };
        match *paint {
            AreaPaint::Solid(c) | AreaPaint::Grained(c) => {
                r.color = c.0;
                r.b = [t.to.bottom, 0.0, 0.0, 0.0];
                if matches!(paint, AreaPaint::Grained(_)) {
                    r.flags |= flag::GRAIN;
                }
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

    pub fn band(&mut self, key: Key, x: (f32, f32), edges: impl Into<Tween<BandEdges>>, style: &BandStyle) {
        let t = edges.into();
        if !BandEdges::finite(x, &t, style.curvature) {
            self.skipping = true;
            return;
        }
        if BandEdges::crossed(&t) {
            self.skipping = true;
            self.fault(FaultKind::CrossedBand, key);
            return;
        }
        self.begin(key);
        let arr = |e: BandEdges| [e.a0, e.a1, e.b0, e.b1];
        let (a, f, two) = Self::two(arr(t.to), arr(t.from));
        let tiled = if style.tiled { flag::TILED } else { 0 };
        let mut r = Record { a, f, kind: kind::BAND, flags: two | tiled, ..Record::default() };
        r.b = [x.0, x.1, style.curvature.max(0.0), 0.0];
        match style.paint {
            BandPaint::Solid(c) => r.color = c.0,
            BandPaint::Grained(c) => {
                r.color = c.0;
                r.flags |= flag::GRAIN;
            }
            BandPaint::Hatch(h) => {
                r.color = h.line.0;
                r.color2 = h.ground.0;
                r.flags |= flag::HATCHED;
                r.b[3] = pack_hatch(h.pitch, h.width);
            }
        }
        self.push(r);
    }

    pub fn sector(&mut self, key: Key, center: Point, radii: (f32, f32), angles: impl Into<Tween<(f32, f32)>>, gap: f32, color: Color) {
        self.begin(key);
        self.push(Self::sector_record(center, radii, angles.into(), gap, color));
    }

    pub fn grained_sector(&mut self, key: Key, center: Point, radii: (f32, f32), angles: impl Into<Tween<(f32, f32)>>, gap: f32, color: Color) {
        self.begin(key);
        let mut record = Self::sector_record(center, radii, angles.into(), gap, color);
        record.flags |= flag::GRAIN;
        self.push(record);
    }

    fn sector_record(center: Point, radii: (f32, f32), t: Tween<(f32, f32)>, gap: f32, color: Color) -> Record {
        let (a, f, two) = Self::two([radii.0, radii.1, t.to.0, t.to.1], [radii.0, radii.1, t.from.0, t.from.1]);
        Record { a, f, b: [center.x, center.y, gap, 0.0], kind: kind::SECTOR, flags: two, color: color.0, ..Record::default() }
    }

    pub fn turning_arc(&mut self, key: Key, center: Point, radii: (f32, f32), sweep: f32, turn: f32, color: Color) {
        self.begin(key);
        let a = [radii.0, radii.1, 0.0, sweep];
        let turn = if turn.is_finite() && turn > 0.0 { turn } else { 0.0 };
        self.push(Record { a, f: a, b: [center.x, center.y, 0.0, turn], kind: kind::SECTOR, color: color.0, ..Record::default() });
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
            f: [f32::from_bits(glass.highlight.0), f32::from_bits(glass.edge.0), source, glass.blur.max(0.0)],
            b: [radius, glass.edge_width, 0.0, 0.0],
            kind: kind::GLASS,
            color: glass.tint.0,
            color2: glass.flat_tint.0,
            ..Record::default()
        });
    }

    pub fn glass_surface(&mut self, key: Key, rect: Rect, material: &scene_style::Material) {
        self.glass_surface_on(key, rect, material, GlassSource::Live);
    }

    pub fn glass_surface_on(&mut self, key: Key, rect: Rect, material: &scene_style::Material, source: GlassSource) {
        for (i, s) in material.shadow.iter().enumerate() {
            if s.colour.alpha > 0.0 {
                self.shadow(key.child(("shadow", i)), rect, material.radius, &Shadow { dx: s.x, dy: s.y, blur: s.blur, spread: s.spread, color: s.colour.into() });
            }
        }
        self.begin(key);
        let packed = crate::record::glass::pack(material.window, material.rim, material.solid, material.grain);
        self.push(Record {
            a: rect.to_array(),
            f: [f32::from_bits(Color::from(material.highlight).0), f32::from_bits(Color::from(material.edge).0), f32::from(source == GlassSource::Live), material.blur.max(0.0)],
            b: [material.radius, material.edge_width, material.saturation, f32::from_bits(packed)],
            kind: kind::GLASS,
            color: Color::from(material.tint).0,
            color2: Color::from(material.flat_tint).0,
            ..Record::default()
        });
    }

    pub fn lens(&mut self, key: Key, rect: Rect, radius: f32, glass: &LensGlass) {
        self.begin(key);
        let packed = crate::record::glass::pack_lens(glass.lens.0, glass.refracts);
        let frost = glass.frost.max(0.0);
        let t = &glass.through;
        let wash = t.wash.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        let live = match glass.source {
            GlassSource::Backdrop => 0.0,
            GlassSource::Live => 1.0,
        };
        self.push(Record {
            a: rect.to_array(),
            f: [glass.lift, f32::from_bits(crate::record::glass::pack_halves(frost, t.gain)), live, frost],
            b: [radius, glass.fade.clamp(0.0, 1.0), t.saturation, f32::from_bits(packed)],
            kind: kind::GLASS,
            color: Color::rgba(wash[0], wash[1], wash[2], 255).0,
            color2: glass.flat_tint.0,
            ..Record::default()
        });
    }

    pub fn hit_area(&mut self, key: Key, rect: impl Into<Tween<Rect>>) {
        let rect = rect.into();
        if ![rect.from, rect.to].iter().flat_map(|r| r.to_array()).all(f32::is_finite) {
            return;
        }
        self.item();
        if self.admit(None).is_none() || !self.join_member(key) {
            return;
        }
        self.build.hits.push(BuiltHit { key, slot: self.pick.slot.id as u16, clip: self.pick.clip.id as u16, rect });
    }

    pub fn clock(&mut self, hour: i32) {
        self.build.clock = Some(hour);
    }

    pub fn node(&mut self, node: Node) -> NodeId {
        let parent = node.parent.map_or(Parent::Active, Parent::Index);
        self.push_node(Node { parent: None, ..node.spoken() }, parent)
    }

    pub fn node_in(&mut self, node: Node, parent: Key) -> NodeId {
        self.push_node(Node { parent: None, ..node.spoken() }, Parent::Key(parent))
    }

    fn push_node(&mut self, node: Node, parent: Parent) -> NodeId {
        self.item();
        let handle = match parent {
            Parent::Active if self.pick.raw & RAW_PARENT != 0 => Some((self.pick.parent.unwrap_or(NodeId(NO_NODE, self.epoch)), true)),
            Parent::Active => self.pick.parent.map(|p| (p, false)),
            Parent::Index(p) => Some((p, true)),
            Parent::Key(_) => None,
        };
        let Some(resolved) = self.admit(handle).filter(|_| self.join_member(node.key)) else { return NodeId(NO_NODE, self.epoch) };
        if let Err(winner) = self.claim_node(node.key) {
            self.fault(FaultKind::DuplicateNode, node.key);
            return winner;
        }
        let parent = match parent {
            Parent::Key(k) => Some(k),
            Parent::Active | Parent::Index(_) => resolved,
        };
        let at = self.build.nodes.len() as u32;
        self.node_keys.insert(node.key, at);
        self.node_epoch.push(self.epoch);
        self.build.nodes.push(BuiltNode { node, slot: self.pick.slot.id as u16, clip: self.pick.clip.id as u16, parent });
        NodeId(at, self.epoch)
    }

    pub fn finish(self) -> Build {
        assert!(self.open.is_none(), "a scene group is still open");
        assert!(self.join.is_none(), "a joined mark is still open");
        self.build
    }
}
