use std::sync::Arc;

use crate::key::{KeyMap, KeySet};
use crate::record::{flag, kind, Record};
use crate::semantics::{Node, NodeId};
use crate::text::ShapedText;
use crate::{Color, Key, Point, Rect, Transform, Tween};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SlotId(pub(crate) u16);

impl SlotId {
    pub const NONE: SlotId = SlotId(0);
}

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Keeping {
    No,
    Retain,
    Kept,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltMark {
    pub key: Key,
    pub slot: u16,
    pub clip: u16,
    pub start: u32,
    pub len: u32,
    pub keeping: Keeping,
}

#[derive(Clone, Debug, Default)]
pub struct Held(pub(crate) Arc<KeySet>);

impl Held {
    pub fn holds(&self, key: Key) -> bool {
        self.0.contains(&key)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct BuiltHit {
    pub key: Key,
    pub slot: u16,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct Build {
    pub(crate) marks: Vec<BuiltMark>,
    pub(crate) records: Vec<Record>,
    pub(crate) slots: Vec<(Key, Transform)>,
    pub(crate) clips: Vec<Rect>,
    pub(crate) hits: Vec<BuiltHit>,
    pub(crate) nodes: Vec<(Node, u16)>,
}

impl Build {
    pub fn mark_count(&self) -> usize {
        self.marks.len()
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }
}

#[derive(Default)]
pub struct SceneBuilder {
    build: Build,
    slot_keys: KeyMap<u16>,
    mark_keys: KeyMap<u32>,
    slot: u16,
    clip: u16,
    held: Option<Held>,
    group: bool,
}

impl SceneBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn slot(&mut self, key: Key, transform: Transform) -> SlotId {
        if let Some(&id) = self.slot_keys.get(&key) {
            self.build.slots[usize::from(id) - 1].1 = transform;
            return SlotId(id);
        }
        self.build.slots.push((key, transform));
        let id = u16::try_from(self.build.slots.len()).expect("more than 65535 slots in one widget");
        self.slot_keys.insert(key, id);
        SlotId(id)
    }

    pub fn clip(&mut self, rect: Rect) -> ClipId {
        if let Some(i) = self.build.clips.iter().position(|c| *c == rect) {
            return ClipId(i as u16 + 1);
        }
        self.build.clips.push(rect);
        ClipId(u16::try_from(self.build.clips.len()).expect("more than 65535 clips in one widget"))
    }

    pub fn set_slot(&mut self, slot: SlotId) {
        self.slot = slot.0;
    }

    pub fn set_clip(&mut self, clip: ClipId) {
        self.clip = clip.0;
    }

    pub fn holding(&mut self, held: Held) {
        self.held = Some(held);
    }

    pub fn keep(&mut self, key: Key) -> bool {
        debug_assert!(!self.group, "keep inside an open group");
        if !self.held.as_ref().is_some_and(|h| h.holds(key)) {
            return false;
        }
        self.open(key, Keeping::Kept);
        true
    }

    pub fn group(&mut self, key: Key) {
        debug_assert!(!self.group, "groups do not nest");
        self.open(key, Keeping::Retain);
        self.group = true;
    }

    pub fn end_group(&mut self) {
        self.group = false;
    }

    fn open(&mut self, key: Key, keeping: Keeping) -> Key {
        let n = self.mark_keys.entry(key).or_insert(0);
        *n += 1;
        debug_assert!(*n == 1, "duplicate mark key {key:?}");
        let key = if *n == 1 { key } else { key.child(*n) };
        self.build.marks.push(BuiltMark { key, slot: self.slot, clip: self.clip, start: self.build.records.len() as u32, len: 0, keeping });
        key
    }

    fn begin(&mut self, key: Key) -> Key {
        if self.group {
            return key;
        }
        self.open(key, Keeping::No)
    }

    fn push(&mut self, mut r: Record) {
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
        self.begin(key);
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

    pub fn hatch(&mut self, key: Key, rect: Rect, hatch: &Hatch) {
        self.begin(key);
        self.push(Record {
            a: rect.to_array(),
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
        self.build.hits.push(BuiltHit { key, slot: self.slot, rect });
    }

    pub fn node(&mut self, node: Node) -> NodeId {
        self.build.nodes.push((node, self.slot));
        NodeId(self.build.nodes.len() as u32 - 1)
    }

    pub fn finish(self) -> Build {
        self.build
    }
}
