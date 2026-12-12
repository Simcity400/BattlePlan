mod builder;
mod fault;
mod geom;
mod key;
pub mod motion;
mod pick;
pub mod record;
mod scene;
mod semantics;
mod text;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;
    use std::thread::LocalKey;

    thread_local! {
        pub static CLIP_COMPARES: Cell<usize> = const { Cell::new(0) };
        pub static ORDER_PUTS: Cell<usize> = const { Cell::new(0) };
        pub static SLOT_SCANS: Cell<usize> = const { Cell::new(0) };
        pub static PLACES: Cell<usize> = const { Cell::new(0) };
        pub static COMPACTIONS: Cell<usize> = const { Cell::new(0) };
        pub static ANCESTORS: Cell<usize> = const { Cell::new(0) };
        pub static ITEM_VISITS: Cell<usize> = const { Cell::new(0) };
        pub static CLIP_REMAP: Cell<usize> = const { Cell::new(0) };
        pub static MOTION_VISITS: Cell<usize> = const { Cell::new(0) };
        pub static HIT_TESTS: Cell<usize> = const { Cell::new(0) };
        pub static OWNED_PICK_VISITS: Cell<usize> = const { Cell::new(0) };
        pub static OWNED_EXTENT_VISITS: Cell<usize> = const { Cell::new(0) };
        pub static OWNED_GRID_BUILDS: Cell<usize> = const { Cell::new(0) };
    }

    pub fn add(counter: &'static LocalKey<Cell<usize>>, n: usize) {
        counter.with(|c| c.set(c.get() + n));
    }

    pub fn take(counter: &'static LocalKey<Cell<usize>>) -> usize {
        counter.with(|c| c.replace(0))
    }
}

pub use builder::{
    ArtId, ArtSize, Area, AreaPaint, BAND_EASE_STEPS, BandEdges, BandPaint, BandStyle, Build, HATCH_STEPS_PER_PX, band_ease, pack_hatch, ClipId, Corners, Glass, GradientStyle, GlassSource, RadialStyle, GroupEnd, Hatch, LensGlass, LensId, Paint, RectStyle, SceneBuilder, Shadow, Through,
    SlotId, Stamp, Stroke, RampId,
};
pub use fault::{Fault, FaultKind, Faults};
pub use geom::{Color, Lanes, Nudge, Point, Rect, Tint, Transform, Tween, Wave, AXIS_FIT_TOLERANCE, NUDGE_LANES, UNTINTED};
pub use key::{Key, KeyMap, StableHasher};
pub use pick::Reach;
pub use scene::{Fades, Hit, Painted, Patch, Presented, ReconcileStats, Run, Scene, WidgetState, repainted};
pub use semantics::{Grid, Node, NodeId, Role, SpokenValue};
pub use text::{GlyphId, NOT_RECORDED, Part, Pill, PlacedGlyph, ShapedText, TextMeasure, Unrecorded, cuts, holds_unrecorded, parts, spoken};
