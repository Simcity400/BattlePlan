pub mod breakdown;
mod lanes;
mod legend;
mod matrix;

pub(crate) use widget_models::heat::{scale, span};

pub use lanes::family::{HeatLanes, ORDER, PICKS};
pub use lanes::layout::{Drag, Size};
pub use matrix::family::{HeatMatrix, ORDER as MATRIX_ORDER};
pub use matrix::layout::MatrixState;
pub use widget_models::heat::{Category, Entry, Gap, Head, LaneHead, LanesBuilder, LanesDelta, LanesModel, LanesSpec, MatrixBuilder, MatrixDelta, MatrixModel, MatrixSpec, Part, Ramp, Range, Run, Scale, Score, Span, Tile, TipFact, cell_tips};
