mod lanes;
mod legend;
mod matrix;
mod scale;
mod span;

#[cfg(test)]
mod kit_tests;

#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;
    use std::thread::LocalKey;

    thread_local! {
        pub static VISITS: Cell<usize> = const { Cell::new(0) };
    }

    pub fn add(counter: &'static LocalKey<Cell<usize>>, n: usize) {
        counter.with(|c| c.set(c.get() + n));
    }

    pub fn take(counter: &'static LocalKey<Cell<usize>>) -> usize {
        counter.with(|c| c.replace(0))
    }
}

pub use lanes::family::{HeatLanes, ORDER, PICKS};
pub use lanes::layout::{Drag, LaneTarget, LanesLayout, LanesState, PlacedLane, PlacedTile, Size, TileLook};
pub use lanes::model::{Gap, LaneHead, LanesBuilder, LanesDelta, LanesModel, LanesSpec, Run, Tile};
pub use matrix::facts::cell_tips;
pub use matrix::family::{HeatMatrix, ORDER as MATRIX_ORDER, SHOWN as MATRIX_SHOWN};
pub use matrix::layout::{CellLook, MatrixLayout, MatrixState, MatrixTarget, PlacedCell, PlacedRow};
pub use matrix::model::{Entry, Head, MatrixBuilder, MatrixDelta, MatrixModel, MatrixSpec, Part, TipFact};
pub use scale::{Category, PER_MILLE, Ramp, Range, Scale};
pub use span::Span;
