pub mod lanes_model;
pub mod matrix_facts;
pub mod matrix_model;
pub mod scale;
pub mod span;

pub const PICKS: &str = "regions";
pub const ORDER: &str = "laneOrder";
pub const MATRIX_ORDER: &str = "countryOrder";
pub const MATRIX_SHOWN: &str = "countries";

pub use lanes_model::{Gap, LaneHead, LanesBuilder, LanesDelta, LanesModel, LanesSpec, Run, Score, Tile};
pub use matrix_facts::cell_tips;
pub use matrix_model::{Entry, Head, MatrixBuilder, MatrixDelta, MatrixModel, MatrixSpec, Part, TipFact};
pub use scale::{Category, Ramp, Range, Scale};
pub use span::Span;
