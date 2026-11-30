mod legend;
mod matrix;
mod scale;
mod span;

#[cfg(test)]
mod kit_tests;

pub use matrix::family::HeatMatrix;
pub use matrix::layout::{CellLook, MatrixLayout, MatrixState, MatrixTarget, PlacedCell, PlacedRow};
pub use matrix::model::{Entry, Head, MatrixBuilder, MatrixDelta, MatrixModel, MatrixSpec};
pub use scale::{Category, Ramp, Range, Scale};
pub use span::Span;
