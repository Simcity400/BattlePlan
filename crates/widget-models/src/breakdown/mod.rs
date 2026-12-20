pub mod facts;
pub mod model;

pub use facts::{MISSING, share_text};
pub use model::{BreakdownBuilder, BreakdownDelta, BreakdownModel, BreakdownSpec, BuildError, Detail, DetailCell, DetailColumn, DetailRow, DetailTable, Form, FORMS, Kind, Outside, PATH, Pair, Who, child_key, col};

pub fn held_options_at(model: &BreakdownModel, level: Option<&str>) -> Vec<widget_data::HeldOption> {
    let within = |a: &str, b: &str| a == b || a.strip_prefix(b).is_some_and(|rest| rest.starts_with(PATH));
    model.spec.0.holds.iter().filter_map(|hold| hold.held(|open| level.is_none_or(|level| within(open.as_str(), level) || within(level, open.as_str())))).collect()
}
