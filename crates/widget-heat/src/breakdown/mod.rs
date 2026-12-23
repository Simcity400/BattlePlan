mod detail;
mod family;
mod layout;
mod level;
mod marks;
mod mosaic;
mod parts;
mod ring;
mod ring_labels;

pub(crate) use widget_models::breakdown::{facts, model};

pub use family::{Breakdown, back, drill_to, tooltip};
pub use layout::{BreakdownLayout, BreakdownState, Drilled, Mark, Size};
pub(crate) use layout::says_nothing_in;
pub use level::{Colour, Level, Piece, Shown, Step};
pub use marks::{bar_rect, list_key};
pub(crate) use marks::marks_into;
pub use widget_models::breakdown::{BreakdownBuilder, BreakdownDelta, BreakdownModel, BreakdownSpec, BuildError, Detail, DetailCell, DetailColumn, DetailRow, DetailTable, FORMS, Form, Kind, MISSING as NOT_RECORDED, Outside, PATH, Pair, Who, child_key, col, share_text};
